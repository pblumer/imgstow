//! Export and conversion of videos (VID-01.2, VID-01.3; ADR 0044). Selected
//! videos are converted with their edit applied (trim, turns, flips, sound)
//! into a container and codecs the user chooses among those the installed
//! FFmpeg can encode, at a chosen size and quality. Every export goes into a
//! new folder outside the library folders, written under a hidden `.partial`
//! name and renamed when complete; every file is checked with ffprobe before
//! it counts. Originals are only read.

use crate::error::{AppError, AppResult};
use crate::export::safe_name;
use crate::model::{Export, ExportKind, ExportStatus, IssueSeverity, Job, JobKind, JobProgress};
use crate::service::{App, MAX_BATCH_ITEMS};
use imgstow_domain::{AssetId, EditRecipe, EditVariantId, ExportId, JobId, JobStatus, MediaKind};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use time::OffsetDateTime;
use time::macros::format_description;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

/// Container and codecs of an exported video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VideoFormat {
    /// MP4 with H.264 and AAC: plays almost everywhere.
    Mp4H264,
    /// WebM with VP9 and Opus: royalty-free, plays in browsers.
    WebmVp9,
    /// WebM with AV1 and Opus: smallest files, slower to make, newer players.
    WebmAv1,
}

impl VideoFormat {
    pub const ALL: [Self; 3] = [Self::Mp4H264, Self::WebmVp9, Self::WebmAv1];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4H264 => "mp4",
            Self::WebmVp9 | Self::WebmAv1 => "webm",
        }
    }
    /// FFmpeg video encoders that can make it, the preferred one first. An
    /// LGPL FFmpeg has no x264; the system's encoder takes its place: Media
    /// Foundation on Windows, VideoToolbox on macOS (ADR 0072).
    pub fn video_encoders(self) -> &'static [&'static str] {
        match self {
            Self::Mp4H264 => &["libx264", "h264_mf", "h264_videotoolbox"],
            Self::WebmVp9 => &["libvpx-vp9"],
            Self::WebmAv1 => &["libsvtav1"],
        }
    }
    /// The video encoder to use, given the encoders FFmpeg has.
    pub fn choose_video_encoder(self, encoders: &BTreeSet<String>) -> Option<&'static str> {
        self.video_encoders().iter().copied().find(|e| encoders.contains(*e))
    }
    /// FFmpeg audio encoder.
    pub fn audio_encoder(self) -> &'static str {
        match self {
            Self::Mp4H264 => "aac",
            Self::WebmVp9 | Self::WebmAv1 => "libopus",
        }
    }
    /// Codec names ffprobe reports for the result: video, audio.
    pub fn codecs(self) -> (&'static str, &'static str) {
        match self {
            Self::Mp4H264 => ("h264", "aac"),
            Self::WebmVp9 => ("vp9", "opus"),
            Self::WebmAv1 => ("av1", "opus"),
        }
    }
}

/// Quality of an exported video: a constant-quality level per codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VideoQuality {
    High,
    Medium,
    Small,
}

/// How a video is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VideoEncoding {
    pub format: VideoFormat,
    pub quality: VideoQuality,
    /// Longer edge in pixels after turning; `None` keeps the size. Videos are
    /// never enlarged.
    pub max_edge: Option<u32>,
    /// Keep the sound (default true); a recipe that removes it wins.
    #[serde(default = "yes")]
    pub keep_audio: bool,
}

fn yes() -> bool {
    true
}

/// Smallest and largest `max_edge` of exported videos.
pub const VIDEO_EXPORT_EDGES: std::ops::RangeInclusive<u32> = 144..=8192;

/// One video to export, with the variant to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VideoExportItem {
    pub asset: AssetId,
    /// The edit variant to apply; when absent, the most recently changed
    /// variant (the unedited video when it has none).
    #[serde(default)]
    pub variant: Option<EditVariantId>,
}

/// What to export and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VideoExportRequest {
    /// Absolute path of an existing folder outside the library folders; the
    /// videos are written into a new folder inside it.
    pub parent: String,
    pub items: Vec<VideoExportItem>,
    pub encoding: VideoEncoding,
}

/// An export format and whether the installed FFmpeg can make it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct VideoFormatOption {
    pub format: VideoFormat,
    pub extension: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub available: bool,
    /// Encoders that are missing, when not available.
    pub missing_encoders: Vec<String>,
}

/// The formats with their availability, given the encoders FFmpeg has
/// (`None`: unknown, nothing is offered).
pub fn video_format_options(encoders: Option<&BTreeSet<String>>) -> Vec<VideoFormatOption> {
    VideoFormat::ALL
        .into_iter()
        .map(|format| {
            let mut missing: Vec<String> = Vec::new();
            if encoders.and_then(|set| format.choose_video_encoder(set)).is_none() {
                // Any of them would do; the preferred one is named.
                missing.extend(format.video_encoders().first().map(|e| (*e).to_owned()));
            }
            let audio = format.audio_encoder();
            if !encoders.is_some_and(|set| set.contains(audio)) {
                missing.push(audio.to_owned());
            }
            let (video_codec, audio_codec) = format.codecs();
            VideoFormatOption {
                format,
                extension: format.extension().into(),
                video_codec: video_codec.into(),
                audio_codec: audio_codec.into(),
                available: missing.is_empty(),
                missing_encoders: missing,
            }
        })
        .collect()
}

/// Everything the renderer needs to convert one video.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoJob {
    pub encoding: VideoEncoding,
    /// Turns, flips, trim and sound (a video recipe).
    pub recipe: EditRecipe,
    /// Duration of the original from the probe.
    pub source_duration_ms: Option<u64>,
    /// Whether the original has a sound track.
    pub source_has_audio: bool,
}

impl VideoJob {
    /// The clip's length: the trim, or the whole video.
    pub fn clip_ms(&self) -> Option<u64> {
        let v = &self.recipe.video;
        let end = v.trim_end_ms.or(self.source_duration_ms)?;
        Some(end.saturating_sub(v.trim_start_ms))
    }
    /// Whether the result has a sound track.
    pub fn with_audio(&self) -> bool {
        self.encoding.keep_audio && !self.recipe.video.mute && self.source_has_audio
    }
}

/// Time limit of an export conversion: thirty times the clip (encoders at
/// high quality are slow), at least five minutes, at most a day.
pub fn export_time_limit(clip_ms: Option<u64>) -> std::time::Duration {
    const MIN: u64 = 300;
    const MAX: u64 = 24 * 3600;
    let secs = clip_ms.map_or(MAX / 4, |ms| (ms / 1000).saturating_mul(30));
    std::time::Duration::from_secs(secs.clamp(MIN, MAX))
}

/// Progress units per video in the job's counters: `processed` and
/// `discovered` of a video export count thousandths of videos, so the
/// progress moves while a long video is converted.
pub const PROGRESS_PER_VIDEO: u64 = 1000;

impl VideoExportRequest {
    fn check(&self, encoders: Option<&BTreeSet<String>>) -> AppResult<()> {
        if self.items.is_empty() || self.items.len() > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "choose 1 to {MAX_BATCH_ITEMS} videos to export"
            )));
        }
        if let Some(edge) = self.encoding.max_edge
            && !VIDEO_EXPORT_EDGES.contains(&edge)
        {
            return Err(AppError::InvalidInput(format!(
                "the size must be between {} and {} pixels",
                VIDEO_EXPORT_EDGES.start(),
                VIDEO_EXPORT_EDGES.end()
            )));
        }
        let option = video_format_options(encoders)
            .into_iter()
            .find(|o| o.format == self.encoding.format)
            .ok_or_else(|| AppError::internal("unknown format"))?;
        if !option.available {
            return Err(AppError::Unavailable(format!(
                "the installed FFmpeg cannot make this format (missing: {})",
                option.missing_encoders.join(", ")
            )));
        }
        Ok(())
    }
}

impl App {
    /// Export formats and whether the installed FFmpeg can make them.
    pub fn video_formats(&self) -> Vec<VideoFormatOption> {
        video_format_options(self.inner.renderer.video_encoders().as_ref())
    }

    /// Starts an export of converted videos into a new folder inside `parent`.
    pub async fn start_video_export(
        &self,
        library: imgstow_domain::LibraryId,
        request: VideoExportRequest,
    ) -> AppResult<Export> {
        request.check(self.inner.renderer.video_encoders().as_ref())?;
        let lib = self.require_library(library).await?;
        let assets: Vec<AssetId> = request.items.iter().map(|i| i.asset).collect();
        self.require_own(library, &assets, &[]).await?;
        let (parent, parent_str) = self.export_parent(&request.parent).await?;
        let running = self.inner.catalog.exports_with_status(ExportStatus::Running).await?;
        if running.iter().any(|e| e.library_id == library) {
            return Err(AppError::Conflict(
                "an export of this library is already running".into(),
            ));
        }
        self.inner.storage.probe_writable(&parent).await?;

        let id = ExportId::new();
        let partial = format!(".imgstow-export-{id}.partial");
        let dir = self.inner.storage.create_export_dir(&parent, &partial).await?;
        let now = OffsetDateTime::now_utc();
        let units = request.items.len() as u64 * PROGRESS_PER_VIDEO;
        let job = Job {
            id: JobId::new(),
            kind: JobKind::VideoExport,
            library_id: library,
            storage_root_id: None,
            status: JobStatus::Running,
            discovered: units,
            processed: 0,
            added: 0,
            updated: 0,
            unchanged: 0,
            missing: 0,
            error_count: 0,
            warning_count: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        self.inner.catalog.create_job(&job).await?;
        let export = Export {
            id,
            library_id: library,
            job_id: job.id,
            kind: ExportKind::Videos,
            parent: parent_str,
            folder: partial,
            status: ExportStatus::Running,
            include_trashed: false,
            include_originals: false,
            assets: 0,
            files: 0,
            bytes: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        if let Err(err) = self.inner.catalog.insert_export(&export).await {
            let _ = self.inner.storage.remove_partial_export(&dir).await;
            return Err(err);
        }
        self.inner
            .catalog
            .append_audit(
                "video_export.start",
                &id.to_string(),
                json!({
                    "library": library.to_string(),
                    "videos": request.items.len(),
                    "format": request.encoding.format,
                    "quality": request.encoding.quality,
                    "max_edge": request.encoding.max_edge,
                    "keep_audio": request.encoding.keep_audio,
                }),
            )
            .await?;
        self.publish_job(job.id).await;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let started = export.clone();
        let final_name = format!(
            "imgstow-videos-{}-{}",
            safe_name(&lib.name, "library"),
            crate::localtime::to_local(now)
                .format(format_description!("[year]-[month]-[day]-[hour][minute][second]"))
                .unwrap_or_default()
        );
        tokio::spawn(async move {
            let mut progress = JobProgress {
                discovered: units,
                ..JobProgress::default()
            };
            let mut export = started;
            let outcome = app
                .write_videos(&mut export, &dir, &request, &mut progress, &cancel)
                .await;
            app.finish_export(export, &dir, &final_name, outcome, &cancel, progress)
                .await;
            app.unregister_job(job.id);
        });
        Ok(export)
    }

    async fn write_videos(
        &self,
        export: &mut Export,
        dir: &Path,
        request: &VideoExportRequest,
        progress: &mut JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let mut names = HashSet::new();
        for (index, item) in request.items.iter().enumerate() {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let base = index as u64 * PROGRESS_PER_VIDEO;
            let label = item.asset.to_string();
            match self
                .export_video(export, dir, request, item, &mut names, base, progress, cancel)
                .await
            {
                Ok(Ok(())) => {
                    progress.added += 1;
                    export.assets += 1;
                    export.files += 1;
                }
                Ok(Err(_)) if cancel.is_cancelled() => return Ok(()),
                Ok(Err(reason)) => {
                    progress.warning_count += 1;
                    self.inner
                        .catalog
                        .add_job_issue(export.job_id, IssueSeverity::Warning, &label, &reason)
                        .await?;
                }
                Err(err) => return Err(err),
            }
            progress.processed = base + PROGRESS_PER_VIDEO;
            self.inner.catalog.update_job_progress(export.job_id, progress).await?;
            self.publish_job(export.job_id).await;
        }
        let sums = self.inner.storage.export_checksums(dir).await?;
        export.bytes = sums.iter().map(|s| s.size).sum();
        Ok(())
    }

    /// Converts one video; `Ok(Err(reason))` when it is skipped or failed.
    #[allow(clippy::too_many_arguments)]
    async fn export_video(
        &self,
        export: &Export,
        dir: &Path,
        request: &VideoExportRequest,
        item: &VideoExportItem,
        names: &mut HashSet<String>,
        base: u64,
        progress: &JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<Result<(), String>> {
        let detail = match self.get_asset(item.asset).await {
            Ok(detail) if detail.library_id == export.library_id => detail,
            Ok(_) | Err(AppError::NotFound(_)) => return Ok(Err("not a medium of this library".into())),
            Err(err) => return Err(err),
        };
        let name = detail.summary.file_name.clone();
        if detail.summary.kind != MediaKind::Video {
            return Ok(Err(format!("'{name}' is a photo; photos are exported as photos")));
        }
        if detail
            .video
            .as_ref()
            .is_some_and(|v| v.playback == crate::video::VideoPlayback::Unavailable)
        {
            return Ok(Err(format!("'{name}' cannot be decoded")));
        }
        let recipe = match self.video_export_recipe(item).await? {
            Ok(recipe) => recipe,
            Err(reason) => return Ok(Err(format!("'{name}': {reason}"))),
        };
        let Some(original) = self.readable(item.asset).await? else {
            return Ok(Err(format!("'{name}' has no reachable copy")));
        };
        let source = match self.original_file(item.asset, &original).await {
            Ok(path) => path,
            Err(err) => return Ok(Err(format!("'{name}' cannot be read ({err})"))),
        };
        let file = unique_video_name(&name, request.encoding.format.extension(), names);
        let output: PathBuf = dir.join(&file);
        let job = VideoJob {
            encoding: request.encoding,
            recipe,
            source_duration_ms: detail.summary.duration_ms,
            source_has_audio: detail.audio_codec.is_some()
                && !detail.video.as_ref().is_some_and(|v| {
                    detail
                        .audio_codec
                        .as_deref()
                        .is_some_and(|a| v.missing_decoders.iter().any(|m| m == a))
                }),
        };
        // Progress within the video, reported at most twice a second.
        let done = Arc::new(AtomicU64::new(0));
        let report = {
            let done = done.clone();
            move |p: f32| {
                done.store(
                    (p.clamp(0.0, 1.0) * PROGRESS_PER_VIDEO as f32) as u64,
                    Ordering::Relaxed,
                )
            }
        };
        let ticker = {
            let app = self.clone();
            let job_id = export.job_id;
            let mut snapshot = progress.clone();
            let done = done.clone();
            let stop = cancel.child_token();
            let guard = stop.clone();
            let handle = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                    }
                    snapshot.processed = base + done.load(Ordering::Relaxed).min(PROGRESS_PER_VIDEO - 1);
                    if app.inner.catalog.update_job_progress(job_id, &snapshot).await.is_ok() {
                        app.publish_job(job_id).await;
                    }
                }
            });
            (guard, handle)
        };
        let result = self
            .inner
            .renderer
            .export_video(&source, &job, &output, &report, cancel)
            .await;
        ticker.0.cancel();
        let _ = ticker.1.await;
        if let Err(err) = result {
            let _ = tokio::fs::remove_file(&output).await;
            return Ok(Err(format!("'{name}' could not be converted ({err})")));
        }
        self.inner.storage.flush_export_file(dir, &file).await?;
        Ok(Ok(()))
    }

    /// The recipe to apply: the named variant's or the most recently changed
    /// one's, or the neutral recipe.
    async fn video_export_recipe(&self, item: &VideoExportItem) -> AppResult<Result<EditRecipe, String>> {
        let variants = self.inner.catalog.edit_variants(item.asset).await?;
        let chosen = match item.variant {
            Some(id) => match variants.into_iter().find(|v| v.id == id) {
                Some(v) => Some(v),
                None => return Ok(Err("the chosen edit variant does not exist".into())),
            },
            None => variants.into_iter().max_by_key(|v| v.updated_at),
        };
        Ok(Ok(chosen.map(|v| v.recipe).unwrap_or_default()))
    }
}

/// `stem.ext`, made unique case-insensitively within the export.
fn unique_video_name(file_name: &str, extension: &str, taken: &mut HashSet<String>) -> String {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem);
    let stem = safe_name(stem, "video");
    let mut name = format!("{stem}.{extension}");
    let mut n = 2;
    while !taken.insert(name.to_lowercase()) {
        name = format!("{stem}-{n}.{extension}");
        n += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn formats_are_offered_only_with_their_encoders() {
        let options = video_format_options(Some(&set(&["libvpx-vp9", "libopus", "aac"])));
        let available: Vec<_> = options.iter().filter(|o| o.available).map(|o| o.format).collect();
        assert_eq!(available, [VideoFormat::WebmVp9]);
        let h264 = options.iter().find(|o| o.format == VideoFormat::Mp4H264).unwrap();
        assert_eq!(h264.missing_encoders, ["libx264"]);
        assert!(video_format_options(None).iter().all(|o| !o.available));
    }

    #[test]
    fn mp4_falls_back_to_the_encoder_of_the_system() {
        let mp4 = |names: &[&str]| {
            let options = video_format_options(Some(&set(names)));
            options.into_iter().find(|o| o.format == VideoFormat::Mp4H264).unwrap()
        };
        assert!(mp4(&["h264_mf", "aac"]).available);
        assert_eq!(mp4(&["h264_mf"]).missing_encoders, ["aac"]);
        let choose = |names: &[&str]| VideoFormat::Mp4H264.choose_video_encoder(&set(names));
        assert_eq!(choose(&["h264_mf"]), Some("h264_mf"));
        assert_eq!(choose(&["h264_videotoolbox"]), Some("h264_videotoolbox"));
        assert_eq!(choose(&["h264_mf", "libx264"]), Some("libx264"), "x264 is preferred");
        assert_eq!(choose(&["libvpx-vp9"]), None);
    }

    #[test]
    fn requests_are_checked() {
        let encoders = set(&["libx264", "aac", "libvpx-vp9", "libopus"]);
        let request = |format, max_edge| VideoExportRequest {
            parent: "/tmp".into(),
            items: vec![VideoExportItem {
                asset: AssetId::new(),
                variant: None,
            }],
            encoding: VideoEncoding {
                format,
                quality: VideoQuality::Medium,
                max_edge,
                keep_audio: true,
            },
        };
        assert!(request(VideoFormat::Mp4H264, Some(1080)).check(Some(&encoders)).is_ok());
        assert!(request(VideoFormat::WebmVp9, None).check(Some(&encoders)).is_ok());
        assert!(request(VideoFormat::Mp4H264, Some(100)).check(Some(&encoders)).is_err());
        assert!(matches!(
            request(VideoFormat::WebmAv1, None).check(Some(&encoders)),
            Err(AppError::Unavailable(_))
        ));
        let mut empty = request(VideoFormat::Mp4H264, None);
        empty.items.clear();
        assert!(empty.check(Some(&encoders)).is_err());
    }

    #[test]
    fn clips_sound_and_limits_follow_the_recipe() {
        let mut job = VideoJob {
            encoding: VideoEncoding {
                format: VideoFormat::WebmVp9,
                quality: VideoQuality::High,
                max_edge: None,
                keep_audio: true,
            },
            recipe: EditRecipe::default(),
            source_duration_ms: Some(10_000),
            source_has_audio: true,
        };
        assert_eq!(job.clip_ms(), Some(10_000));
        assert!(job.with_audio());
        job.recipe.video.trim_start_ms = 2_000;
        job.recipe.video.trim_end_ms = Some(5_500);
        assert_eq!(job.clip_ms(), Some(3_500));
        job.recipe.video.mute = true;
        assert!(!job.with_audio());
        assert_eq!(export_time_limit(Some(3_500)).as_secs(), 300);
        assert_eq!(export_time_limit(Some(3_600_000)).as_secs(), 24 * 3600);
        let mut taken = HashSet::new();
        assert_eq!(unique_video_name("Clip.MOV", "mp4", &mut taken), "Clip.mp4");
        assert_eq!(unique_video_name("clip.mkv", "mp4", &mut taken), "clip-2.mp4");
    }
}
