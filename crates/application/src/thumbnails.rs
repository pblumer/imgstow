//! Regenerable thumbnail cache. Derivatives are keyed by library, content hash
//! and size, and for an edited photo also by its edit (ADR 0036); they never
//! replace or touch the original.

use crate::error::{AppError, AppResult};
use crate::model::{DerivativeRecord, DerivativeStatus};
use crate::service::App;
use imgstow_domain::{AssetId, EditRecipe, LibraryId, MediaFormat, MediaKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::OwnedSemaphorePermit;

/// Longer edge of grid thumbnails in pixels.
pub const THUMBNAIL_EDGE: u32 = 320;
/// Longer edge of the viewer's preview in pixels (LIB-02.5).
pub const PREVIEW_EDGE: u32 = 2048;

/// New thumbnails between two checks of the cache size.
const RENDERS_PER_CHECK: u64 = 200;
/// A cached thumbnail used again is marked as recently used at most this often
/// (one metadata write instead of one per request).
const TOUCH_AFTER: Duration = Duration::from_secs(3600);
/// Eviction removes thumbnails until the cache is at this share of the budget.
const EVICT_TO_PERCENT: u64 = 90;

impl App {
    /// `c2`: photos are converted to sRGB since ADR 0076. Older files without
    /// it have wrong colours, or are too dark for RAW, and are rendered again.
    fn thumbnail_path(&self, library: LibraryId, sha256: &str, format: MediaFormat, edge: u32) -> PathBuf {
        if format.kind() == MediaKind::Video {
            return self.outdated_thumbnail_path(library, sha256, edge);
        }
        self.cache_file(library, sha256, &format!("{sha256}-{edge}-c2.jpg"))
    }

    fn outdated_thumbnail_path(&self, library: LibraryId, sha256: &str, edge: u32) -> PathBuf {
        self.cache_file(library, sha256, &format!("{sha256}-{edge}.jpg"))
    }

    pub(crate) fn cache_file(&self, library: LibraryId, sha256: &str, name: &str) -> PathBuf {
        let shard = &sha256[..2.min(sha256.len())];
        self.inner
            .config
            .cache_dir
            .join(library.to_string())
            .join("thumbnails")
            .join(shard)
            .join(name)
    }

    /// Returns the path of a cached thumbnail, rendering it on demand. A cached
    /// thumbnail never waits for a render slot. An edited photo shows its edit
    /// (ADR 0036) unless `original` is set.
    pub async fn thumbnail(&self, asset: AssetId, original: bool) -> AppResult<PathBuf> {
        self.shown(asset, THUMBNAIL_EDGE, original).await
    }

    /// The viewer's preview (longer edge [`PREVIEW_EDGE`], orientation applied),
    /// cached like thumbnails; edited like [`App::thumbnail`].
    pub async fn preview(&self, asset: AssetId, original: bool) -> AppResult<PathBuf> {
        self.shown(asset, PREVIEW_EDGE, original).await
    }

    /// The edit a photo is shown with: the most recently changed variant, when
    /// its recipe changes the picture. Returns the variant's token (id and
    /// concurrency revision, as `AssetSummary::edit`) and the recipe.
    pub(crate) async fn shown_edit(&self, asset: AssetId) -> AppResult<Option<(String, EditRecipe)>> {
        let variants = self.inner.catalog.edit_variants(asset).await?;
        Ok(variants
            .into_iter()
            .max_by(|a, b| {
                a.updated_at
                    .cmp(&b.updated_at)
                    .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
            })
            .filter(|v| v.edited)
            .map(|v| (format!("{}-{}", v.id, v.revision), v.recipe)))
    }

    async fn shown(&self, asset: AssetId, edge: u32, original: bool) -> AppResult<PathBuf> {
        if !original && let Some((token, recipe)) = self.shown_edit(asset).await? {
            return self.edited_derivative(asset, edge, &token, &recipe).await;
        }
        self.derivative(asset, edge).await
    }

    /// A cached derivative of an edited photo, keyed by content, size and edit.
    async fn edited_derivative(
        &self,
        asset: AssetId,
        edge: u32,
        token: &str,
        recipe: &EditRecipe,
    ) -> AppResult<PathBuf> {
        let inner = &self.inner;
        let original = self.require_readable(asset).await?;
        let (sha256, format) = (original.sha256.clone(), original.format);
        if sha256.len() < 2 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::internal("catalog contains an invalid content hash"));
        }
        let output = self.cache_file(original.library, &sha256, &format!("{sha256}-{edge}-e{token}.jpg"));
        if tokio::fs::try_exists(&output).await.unwrap_or(false) {
            inner.metrics.thumbnail_hits.fetch_add(1, Ordering::Relaxed);
            let path = output.clone();
            tokio::task::spawn_blocking(move || touch(&path));
            return Ok(output);
        }
        let permit = inner
            .thumbnail_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(AppError::internal)?;
        if tokio::fs::try_exists(&output).await.unwrap_or(false) {
            return Ok(output);
        }
        inner.metrics.thumbnail_misses.fetch_add(1, Ordering::Relaxed);
        let source = self.original_file(asset, &original).await?;
        let parent = output
            .parent()
            .ok_or_else(|| AppError::internal("invalid cache path"))?;
        tokio::fs::create_dir_all(parent).await.map_err(AppError::internal)?;
        let temp = parent.join(format!(".{}.{}.tmp.jpg", sha256, imgstow_domain::JobId::new()));
        let started = Instant::now();
        let result = inner
            .renderer
            .render_edited_derivative(&source, format, recipe, edge, &temp)
            .await;
        drop(permit);
        crate::metrics::Metrics::time(&inner.metrics.thumbnail_render, started.elapsed());
        match result {
            Ok(()) => {
                tokio::fs::rename(&temp, &output).await.map_err(AppError::internal)?;
                if inner.renders_since_check.fetch_add(1, Ordering::Relaxed) + 1 >= RENDERS_PER_CHECK {
                    self.check_cache_budget();
                }
                Ok(output)
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&temp).await;
                Err(err)
            }
        }
    }

    async fn derivative(&self, asset: AssetId, edge: u32) -> AppResult<PathBuf> {
        let mut outdated = None;
        if let Some(original) = self.readable(asset).await?
            && original.sha256.len() >= 2
            && original.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let cached = self.thumbnail_path(original.library, &original.sha256, original.format, edge);
            if tokio::fs::try_exists(&cached).await.unwrap_or(false) {
                self.inner.metrics.thumbnail_hits.fetch_add(1, Ordering::Relaxed);
                let path = cached.clone();
                tokio::task::spawn_blocking(move || touch(&path));
                return Ok(cached);
            }
            outdated = Some(self.outdated_thumbnail_path(original.library, &original.sha256, edge));
        }
        let permit = self
            .inner
            .thumbnail_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(AppError::internal)?;
        let rendered = self.render_thumbnail_with_permit(asset, edge, permit).await;
        // The original cannot be read right now: better the old one than none.
        if let (Err(AppError::Unavailable(_)), Some(outdated)) = (&rendered, outdated)
            && tokio::fs::try_exists(&outdated).await.unwrap_or(false)
        {
            return Ok(outdated);
        }
        rendered
    }

    pub(crate) async fn render_thumbnail_with_permit(
        &self,
        asset: AssetId,
        edge: u32,
        permit: OwnedSemaphorePermit,
    ) -> AppResult<PathBuf> {
        let inner = &self.inner;
        let original = self.require_readable(asset).await?;
        let (sha256, format) = (original.sha256.clone(), original.format);
        if sha256.len() < 2 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::internal("catalog contains an invalid content hash"));
        }
        let output = self.thumbnail_path(original.library, &sha256, format, edge);
        if tokio::fs::try_exists(&output).await.unwrap_or(false) {
            // Rendered by another request while this one waited for a slot.
            return Ok(output);
        }
        inner.metrics.thumbnail_misses.fetch_add(1, Ordering::Relaxed);

        let variant = format!("thumb-{edge}");
        let generator = inner.renderer.generator();
        if let Some(existing) = inner
            .catalog
            .get_derivative(original.library, &sha256, &variant)
            .await?
            && existing.status == DerivativeStatus::Failed
            && existing.generator == generator
        {
            return Err(AppError::Unsupported(
                existing
                    .error
                    .unwrap_or_else(|| "thumbnail could not be generated".into()),
            ));
        }

        let source = self.original_file(asset, &original).await?;
        let parent = output
            .parent()
            .ok_or_else(|| AppError::internal("invalid cache path"))?;
        tokio::fs::create_dir_all(parent).await.map_err(AppError::internal)?;
        let temp = parent.join(format!(".{}.{}.tmp.jpg", sha256, imgstow_domain::JobId::new()));

        let started = Instant::now();
        let result = inner.renderer.render(&source, format, edge, &temp).await;
        drop(permit);
        crate::metrics::Metrics::time(&inner.metrics.thumbnail_render, started.elapsed());
        match result {
            Ok(()) => {
                tokio::fs::rename(&temp, &output).await.map_err(AppError::internal)?;
                let outdated = self.outdated_thumbnail_path(original.library, &sha256, edge);
                if outdated != output {
                    let _ = tokio::fs::remove_file(&outdated).await;
                }
                if inner.renders_since_check.fetch_add(1, Ordering::Relaxed) + 1 >= RENDERS_PER_CHECK {
                    self.check_cache_budget();
                }
                inner
                    .catalog
                    .put_derivative(
                        original.library,
                        &sha256,
                        &variant,
                        &DerivativeRecord {
                            status: DerivativeStatus::Ready,
                            generator,
                            error: None,
                        },
                    )
                    .await?;
                Ok(output)
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&temp).await;
                // Only content-related failures are remembered; a missing tool
                // must not poison the cache once the tool is installed.
                if matches!(err, AppError::Unsupported(_)) {
                    inner
                        .catalog
                        .put_derivative(
                            original.library,
                            &sha256,
                            &variant,
                            &DerivativeRecord {
                                status: DerivativeStatus::Failed,
                                generator,
                                error: Some(err.to_string()),
                            },
                        )
                        .await?;
                }
                Err(err)
            }
        }
    }
}

impl App {
    /// Keeps the thumbnail cache within its budget in the background; at most
    /// one check runs at a time. Also measures the cache size for the metrics.
    pub fn check_cache_budget(&self) {
        let inner = &self.inner;
        if inner.cache_check.swap(true, Ordering::AcqRel) {
            return;
        }
        inner.renders_since_check.store(0, Ordering::Relaxed);
        let app = self.clone();
        tokio::spawn(async move {
            let dir = app.inner.config.cache_dir.clone();
            let budget = app.inner.config.cache_budget_bytes;
            match tokio::task::spawn_blocking(move || enforce_budget(&dir, budget)).await {
                Ok(outcome) => {
                    let m = &app.inner.metrics;
                    m.cache_bytes.store(outcome.bytes_after, Ordering::Relaxed);
                    m.cache_evicted_files
                        .fetch_add(outcome.evicted_files, Ordering::Relaxed);
                    m.cache_evicted_bytes
                        .fetch_add(outcome.evicted_bytes, Ordering::Relaxed);
                    if outcome.evicted_files > 0 {
                        tracing::info!(
                            files = outcome.evicted_files,
                            bytes = outcome.evicted_bytes,
                            "removed least recently used thumbnails to stay within the cache budget"
                        );
                    }
                }
                Err(err) => tracing::warn!(error = %err, "thumbnail cache check failed"),
            }
            app.inner.cache_check.store(false, Ordering::Release);
        });
    }
}

/// [`touch`] in the background.
pub(crate) fn touch_later(path: PathBuf) {
    tokio::task::spawn_blocking(move || touch(&path));
}

/// Marks a cached thumbnail as recently used (its modification time), unless
/// that happened within [`TOUCH_AFTER`].
fn touch(path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else { return };
    let now = SystemTime::now();
    if meta
        .modified()
        .is_ok_and(|m| now.duration_since(m).unwrap_or_default() < TOUCH_AFTER)
    {
        return;
    }
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(now);
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Eviction {
    pub(crate) bytes_after: u64,
    pub(crate) evicted_files: u64,
    pub(crate) evicted_bytes: u64,
}

/// Measures the thumbnails below `cache_dir/<library>/thumbnails` and, when
/// they exceed `budget` (0: no limit), removes the least recently used ones
/// until they take at most [`EVICT_TO_PERCENT`] of it. Only finished
/// thumbnails, converted video previews and Motion Photo videos (`*.jpg`,
/// `*.webm`, `*.mp4`, not hidden temporary files) are considered; nothing
/// outside the cache is touched.
pub(crate) fn enforce_budget(cache_dir: &Path, budget: u64) -> Eviction {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let Ok(libraries) = std::fs::read_dir(cache_dir) else {
        return Eviction::default();
    };
    for library in libraries.flatten() {
        let Ok(shards) = std::fs::read_dir(library.path().join("thumbnails")) else {
            continue;
        };
        for shard in shards.flatten() {
            let Ok(entries) = std::fs::read_dir(shard.path()) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.')
                    || !(name.ends_with(".jpg") || name.ends_with(".webm") || name.ends_with(".mp4"))
                {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_file() {
                    files.push((
                        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        meta.len(),
                        entry.path(),
                    ));
                }
            }
        }
    }
    let mut bytes: u64 = files.iter().map(|f| f.1).sum();
    let mut outcome = Eviction::default();
    if budget == 0 || bytes <= budget {
        outcome.bytes_after = bytes;
        return outcome;
    }
    let target = budget / 100 * EVICT_TO_PERCENT;
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    for (_, len, path) in files {
        if bytes <= target {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            bytes -= len;
            outcome.evicted_files += 1;
            outcome.evicted_bytes += len;
        }
    }
    outcome.bytes_after = bytes;
    outcome
}

/// A video the browser can play as it is (VID-01.1; ADR 0042).
pub struct PlayableVideo {
    pub path: PathBuf,
    pub content_type: &'static str,
    pub size: u64,
}

impl App {
    /// The original of a video whose container and codecs browsers commonly
    /// play (see [`crate::video::video_info`]), for streaming to the viewer.
    /// Other media are refused.
    pub async fn playable_video(&self, asset: AssetId) -> AppResult<PlayableVideo> {
        use crate::video::{VideoPlayback, original_content_type};
        let detail = self.get_asset(asset).await?;
        let playback = detail.video.as_ref().map(|v| v.playback);
        let content_type = original_content_type(detail.summary.format)
            .filter(|_| playback == Some(VideoPlayback::Original))
            .ok_or_else(|| {
                AppError::Unsupported(format!(
                    "this {} video is played from a converted preview",
                    detail.summary.format.as_str()
                ))
            })?;
        let original = self.require_readable(asset).await?;
        let path = self.original_file(asset, &original).await?;
        let size = tokio::fs::metadata(&path).await.map_err(AppError::internal)?.len();
        Ok(PlayableVideo {
            path,
            content_type,
            size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, name: &str, len: usize, age_secs: u64) -> PathBuf {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![0u8; len]).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age_secs))
            .unwrap();
        path
    }

    #[test]
    fn the_least_recently_used_thumbnails_go_first() {
        let dir = std::env::temp_dir().join(format!("imgstow-evict-{}", imgstow_domain::JobId::new()));
        let oldest = put(&dir, "lib/thumbnails/aa/aa1-320.jpg", 400, 4000);
        let old = put(&dir, "lib/thumbnails/bb/bb1-320.jpg", 400, 3000);
        let recent = put(&dir, "lib/thumbnails/cc/cc1-320.jpg", 400, 10);
        let temp = put(&dir, "lib/thumbnails/aa/.aa2.x.tmp.jpg", 5000, 9000);
        let converting = put(&dir, "lib/thumbnails/aa/.aa3.x.tmp.webm", 5000, 9000);
        let other = put(&dir, "lib/previews/aa/aa1-2048.jpg", 5000, 9000);

        // Within the budget (or without one) nothing is removed.
        assert_eq!(enforce_budget(&dir, 0).bytes_after, 1200);
        assert_eq!(enforce_budget(&dir, 1200).evicted_files, 0);

        // 1200 bytes against a budget of 1000: down to at most 900, oldest first.
        let outcome = enforce_budget(&dir, 1000);
        assert_eq!(
            outcome,
            Eviction {
                bytes_after: 800,
                evicted_files: 1,
                evicted_bytes: 400
            }
        );
        assert!(!oldest.exists());
        assert!(old.exists() && recent.exists(), "more recently used thumbnails stay");
        // A smaller budget removes the next oldest.
        assert_eq!(enforce_budget(&dir, 500).evicted_files, 1);
        assert!(!old.exists() && recent.exists());
        assert!(
            temp.exists() && converting.exists() && other.exists(),
            "temporary and other files are not touched"
        );
        // Converted video previews count and go by age like thumbnails.
        let video = put(&dir, "lib/thumbnails/ee/ee1-video-1280.webm", 600, 50_000);
        assert_eq!(enforce_budget(&dir, 900).evicted_files, 1);
        assert!(!video.exists() && recent.exists());

        // Touching marks a thumbnail as used now.
        let again = put(&dir, "lib/thumbnails/dd/dd1-320.jpg", 10, 99_999);
        touch(&again);
        let age = SystemTime::now()
            .duration_since(std::fs::metadata(&again).unwrap().modified().unwrap())
            .unwrap_or_default();
        assert!(age < Duration::from_secs(60));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
