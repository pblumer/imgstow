//! Converted video previews (VID-01.1, VID-01.3; ADR 0042). A video that the
//! browser cannot play gets a WebM copy with VP9 and Opus in the thumbnail
//! cache. Conversions run in the background one at a time, report progress,
//! can be cancelled and are limited in time, threads, pixels and size. A
//! content failure is remembered per generator like a failed thumbnail and
//! can be retried on request; a cancel, a time limit or a missing tool is
//! never remembered. The original is only read.

use crate::error::{AppError, AppResult};
use crate::model::{DerivativeRecord, DerivativeStatus};
use crate::service::App;
use crate::thumbnails::PlayableVideo;
use crate::video::{VIDEO_PREVIEW_EDGE, VideoPlayback, VideoPreviewRequest};
use imgstow_domain::{AssetId, LibraryId, MediaKind};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

/// Derivative record name of converted previews.
fn variant() -> String {
    format!("video-{VIDEO_PREVIEW_EDGE}")
}

/// Where a converted preview stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VideoPreviewStatus {
    /// Not made yet and not running.
    Missing,
    /// Waiting for another conversion to finish.
    Queued,
    /// FFmpeg is converting; see `progress`.
    Converting,
    /// Ready to play.
    Ready,
    /// The conversion failed; see `error`. Retrying is possible.
    Failed,
}

/// State of a video's converted preview.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct VideoPreviewState {
    pub status: VideoPreviewStatus,
    /// 0 to 1 while converting, when the duration is known.
    pub progress: Option<f32>,
    pub error: Option<String>,
}

impl VideoPreviewState {
    fn of(status: VideoPreviewStatus) -> Self {
        Self {
            status,
            progress: None,
            error: None,
        }
    }
    fn failed(error: String) -> Self {
        Self {
            status: VideoPreviewStatus::Failed,
            progress: None,
            error: Some(error),
        }
    }
}

/// A conversion in the registry: running (queued until `started`) or ended
/// with an error that is not remembered in the catalog (time limit, missing
/// tool), shown until the next attempt.
pub(crate) enum Conversion {
    Running {
        started: Arc<AtomicBool>,
        /// f32 bits of the progress, `u32::MAX` while unknown.
        progress: Arc<AtomicU32>,
        cancel: CancellationToken,
    },
    Failed(String),
}

/// Everything about one video needed to convert it.
struct Source {
    library: LibraryId,
    sha256: String,
    output: PathBuf,
    request: VideoPreviewRequest,
    playback: VideoPlayback,
    missing: Vec<String>,
}

impl App {
    async fn preview_source(&self, asset: AssetId) -> AppResult<Source> {
        let detail = self.get_asset(asset).await?;
        if detail.summary.kind != MediaKind::Video {
            return Err(AppError::InvalidInput("only videos have converted previews".into()));
        }
        let info = detail
            .video
            .clone()
            .ok_or_else(|| AppError::internal("video facts missing"))?;
        let (root, _, sha256, _) = self
            .inner
            .catalog
            .readable_location(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this asset".into()))?;
        if sha256.len() < 2 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::internal("catalog contains an invalid content hash"));
        }
        let output = self.cache_file(root.library_id, &sha256, &format!("{sha256}-{}.webm", variant()));
        let audio_missing = detail
            .audio_codec
            .as_deref()
            .is_some_and(|a| info.missing_decoders.iter().any(|m| m == a));
        Ok(Source {
            library: root.library_id,
            sha256,
            output,
            request: VideoPreviewRequest {
                max_edge: VIDEO_PREVIEW_EDGE,
                duration_ms: detail.summary.duration_ms,
                audio: detail.audio_codec.is_some() && !audio_missing,
            },
            playback: info.playback,
            missing: info.missing_decoders,
        })
    }

    fn registry_key(source: &Source) -> String {
        format!("{}/{}", source.library, source.sha256)
    }

    async fn preview_state_of(&self, source: &Source, retry: bool) -> AppResult<VideoPreviewState> {
        if source.playback == VideoPlayback::Unavailable {
            let reason = if source.missing.is_empty() {
                "the file could not be read as a video".to_owned()
            } else {
                format!("no decoder installed for: {}", source.missing.join(", "))
            };
            return Ok(VideoPreviewState::failed(reason));
        }
        if tokio::fs::try_exists(&source.output).await.unwrap_or(false) {
            return Ok(VideoPreviewState::of(VideoPreviewStatus::Ready));
        }
        {
            let registry = self.inner.video_previews.lock().map_err(AppError::internal)?;
            match registry.get(&Self::registry_key(source)) {
                Some(Conversion::Running { started, progress, .. }) => {
                    let started = started.load(Ordering::Acquire);
                    let bits = progress.load(Ordering::Relaxed);
                    return Ok(VideoPreviewState {
                        status: if started {
                            VideoPreviewStatus::Converting
                        } else {
                            VideoPreviewStatus::Queued
                        },
                        progress: (started && bits != u32::MAX).then(|| f32::from_bits(bits)),
                        error: None,
                    });
                }
                Some(Conversion::Failed(error)) if !retry => return Ok(VideoPreviewState::failed(error.clone())),
                _ => {}
            }
        }
        if !retry
            && let Some(record) = self
                .inner
                .catalog
                .get_derivative(source.library, &source.sha256, &variant())
                .await?
            && record.status == DerivativeStatus::Failed
            && record.generator == self.inner.renderer.generator()
        {
            return Ok(VideoPreviewState::failed(
                record
                    .error
                    .unwrap_or_else(|| "the video could not be converted".into()),
            ));
        }
        Ok(VideoPreviewState::of(VideoPreviewStatus::Missing))
    }

    /// The state of a video's converted preview.
    pub async fn video_preview(&self, asset: AssetId) -> AppResult<VideoPreviewState> {
        let source = self.preview_source(asset).await?;
        self.preview_state_of(&source, false).await
    }

    /// Starts converting a video's preview unless it is ready, running or
    /// failed; `retry` starts again after a failure.
    pub async fn start_video_preview(&self, asset: AssetId, retry: bool) -> AppResult<VideoPreviewState> {
        let source = self.preview_source(asset).await?;
        let state = self.preview_state_of(&source, retry).await?;
        let startable = state.status == VideoPreviewStatus::Missing
            || (retry && state.status == VideoPreviewStatus::Failed && source.playback != VideoPlayback::Unavailable);
        if !startable {
            return Ok(state);
        }
        let key = Self::registry_key(&source);
        let started = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(u32::MAX));
        let cancel = self.inner.events_closed.child_token();
        let running = {
            let mut registry = self.inner.video_previews.lock().map_err(AppError::internal)?;
            let running = matches!(registry.get(&key), Some(Conversion::Running { .. }));
            if !running {
                registry.insert(
                    key.clone(),
                    Conversion::Running {
                        started: started.clone(),
                        progress: progress.clone(),
                        cancel: cancel.clone(),
                    },
                );
            }
            running
        };
        if running {
            return self.preview_state_of(&source, false).await;
        }
        let app = self.clone();
        tokio::spawn(async move {
            let result = app.convert_preview(asset, &source, &started, &progress, &cancel).await;
            let Ok(mut registry) = app.inner.video_previews.lock() else {
                return;
            };
            match result {
                Ok(()) => {
                    registry.remove(&key);
                }
                Err(_) if cancel.is_cancelled() => {
                    registry.remove(&key);
                }
                Err(AppError::Unsupported(_)) => {
                    // Remembered in the catalog by `convert_preview`.
                    registry.remove(&key);
                }
                Err(err) => {
                    tracing::warn!(%asset, error = %err, "video preview conversion failed");
                    registry.insert(key, Conversion::Failed(err.to_string()));
                }
            }
        });
        Ok(VideoPreviewState::of(VideoPreviewStatus::Queued))
    }

    async fn convert_preview(
        &self,
        asset: AssetId,
        source: &Source,
        started: &AtomicBool,
        progress: &Arc<AtomicU32>,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let inner = &self.inner;
        let _slot = tokio::select! {
            slot = inner.video_slots.clone().acquire_owned() => slot.map_err(AppError::internal)?,
            () = cancel.cancelled() => return Err(AppError::Unavailable("cancelled".into())),
        };
        started.store(true, Ordering::Release);
        let (root, relative, _, _) = inner
            .catalog
            .readable_location(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this asset".into()))?;
        let file = inner.storage.local_file(&root, &relative).await?;
        let parent = source
            .output
            .parent()
            .ok_or_else(|| AppError::internal("invalid cache path"))?;
        tokio::fs::create_dir_all(parent).await.map_err(AppError::internal)?;
        let temp = parent.join(format!(".{}.{}.tmp.webm", source.sha256, imgstow_domain::JobId::new()));
        let generator = inner.renderer.generator();
        let report = {
            let progress = progress.clone();
            move |p: f32| progress.store(p.to_bits(), Ordering::Relaxed)
        };
        let result = inner
            .renderer
            .convert_video_preview(&file, &source.request, &temp, &report, cancel)
            .await;
        let record = |status, error| DerivativeRecord {
            status,
            generator: generator.clone(),
            error,
        };
        match result {
            Ok(()) => {
                tokio::fs::rename(&temp, &source.output)
                    .await
                    .map_err(AppError::internal)?;
                self.check_cache_budget();
                inner
                    .catalog
                    .put_derivative(
                        source.library,
                        &source.sha256,
                        &variant(),
                        &record(DerivativeStatus::Ready, None),
                    )
                    .await
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&temp).await;
                if matches!(err, AppError::Unsupported(_)) && !cancel.is_cancelled() {
                    inner
                        .catalog
                        .put_derivative(
                            source.library,
                            &source.sha256,
                            &variant(),
                            &record(DerivativeStatus::Failed, Some(err.to_string())),
                        )
                        .await?;
                }
                Err(err)
            }
        }
    }

    /// Stops a queued or running conversion; nothing is remembered.
    pub async fn cancel_video_preview(&self, asset: AssetId) -> AppResult<VideoPreviewState> {
        let source = self.preview_source(asset).await?;
        {
            let mut registry = self.inner.video_previews.lock().map_err(AppError::internal)?;
            let key = Self::registry_key(&source);
            match registry.get(&key) {
                Some(Conversion::Running { cancel, .. }) => cancel.cancel(),
                Some(Conversion::Failed(_)) => {
                    registry.remove(&key);
                }
                None => {}
            }
        }
        Ok(VideoPreviewState::of(VideoPreviewStatus::Missing))
    }

    /// The converted preview of a video for streaming, when it is ready.
    pub async fn video_preview_file(&self, asset: AssetId) -> AppResult<PlayableVideo> {
        let source = self.preview_source(asset).await?;
        let size = match tokio::fs::metadata(&source.output).await {
            Ok(meta) => meta.len(),
            Err(_) => return Err(AppError::NotFound("the converted preview is not ready".into())),
        };
        crate::thumbnails::touch_later(source.output.clone());
        Ok(PlayableVideo {
            path: source.output,
            content_type: "video/webm",
            size,
        })
    }
}
