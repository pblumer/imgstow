//! Offline copies (STO-03, ADR 0050): media and albums pinned by the user are
//! kept available while their storage is unreachable: a bucket without
//! network, a NAS or an external drive that is not connected.
//!
//! The originals are kept in an offline store next to the cache, keyed by
//! their SHA-256 and checked against it when stored. The store is never
//! trimmed like a cache: a copy goes only when no library wants it any more.
//! Media that already have a copy on the disk the store is on need none.
//! Reads fall back to the offline copy when no copy on storage can be read.

use crate::error::{AppError, AppResult};
use crate::model::{IssueSeverity, Job, JobKind, JobProgress, ProviderKind, StorageRoot};
use crate::service::App;
use imgstow_domain::{
    AccessMode, AlbumId, AssetId, Availability, JobId, JobStatus, LibraryId, MediaFormat, RelativeMediaPath,
    ScanFilter, StorageRootId,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use utoipa::ToSchema;

/// Most media or albums in one pin request.
pub const MAX_PIN_ITEMS: usize = 5000;
/// Kept free on the disk of the offline store.
const FREE_RESERVE_BYTES: u64 = 512 << 20;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);

/// Pins or unpins media and albums for offline use.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct OfflinePinRequest {
    #[serde(default)]
    pub assets: Vec<AssetId>,
    /// Albums: every medium in them, also media added later.
    #[serde(default)]
    pub albums: Vec<AlbumId>,
    /// `true` to keep them offline, `false` to stop.
    pub pinned: bool,
}

/// What is kept offline in a library, and how much of it is stored.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct OfflineStatus {
    /// Pinned media, directly or through a pinned album (with Live Photo videos).
    pub pinned_media: u64,
    /// Pinned albums.
    pub pinned_albums: Vec<AlbumId>,
    /// Pinned media with a copy in the offline store.
    pub stored_media: u64,
    pub stored_bytes: u64,
    /// Pinned media already on the disk of the offline store (no copy needed).
    pub on_this_disk: u64,
    /// Pinned media still to be stored.
    pub waiting_media: u64,
    pub waiting_bytes: u64,
    /// Of those, media without a reachable copy right now.
    pub unreachable_media: u64,
    /// Free space on the disk of the offline store, where known.
    pub free_bytes: Option<u64>,
    /// The last sync of this library.
    pub last_sync: Option<Job>,
}

/// Whether a medium is kept offline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OfflineState {
    /// Pinned itself, or in a pinned album (or the video of a pinned Live Photo).
    pub pinned: bool,
    /// Its original is in the offline store.
    pub stored: bool,
}

/// A pinned medium as the catalog sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineWanted {
    pub library: LibraryId,
    pub asset: AssetId,
    pub sha256: String,
    pub size_bytes: u64,
    /// The original is in the offline store.
    pub stored: bool,
    /// Filesystem roots with a present copy, not offline.
    pub local_roots: Vec<StorageRootId>,
}

/// Where an original can be read: on storage, or from its offline copy.
pub(crate) struct Readable {
    pub library: LibraryId,
    pub sha256: String,
    pub format: MediaFormat,
    source: Source,
}

enum Source {
    Storage(Box<StorageRoot>, RelativeMediaPath),
    Offline(PathBuf),
}

impl App {
    /// The offline store (next to the cache, never trimmed with it).
    pub(crate) fn offline_dir(&self) -> PathBuf {
        self.inner.config.cache_dir.with_file_name("offline")
    }

    fn offline_file(&self, sha256: &str) -> PathBuf {
        self.offline_dir().join(&sha256[..2]).join(sha256)
    }

    /// The offline store as a transient managed folder (never stored in the
    /// catalog), so copies into it are staged, checked and placed without
    /// replacing anything, like every other copy (ADR 0030).
    fn offline_root(&self, library: LibraryId) -> StorageRoot {
        StorageRoot {
            id: StorageRootId::new(),
            library_id: library,
            provider: ProviderKind::Filesystem,
            location: self.offline_dir().to_string_lossy().into_owned(),
            display_name: "offline copies".into(),
            access_mode: AccessMode::ReadWrite,
            availability: Availability::Online,
            created_at: OffsetDateTime::now_utc(),
            last_scan_at: None,
            scan_filter: ScanFilter::default(),
            auto_scan_minutes: None,
            connection: None,
        }
    }

    /// Where the original of an asset can be read now: a reachable copy on
    /// storage, else its offline copy.
    pub(crate) async fn readable(&self, asset: AssetId) -> AppResult<Option<Readable>> {
        if let Some((root, relative, sha256, format)) = self.inner.catalog.readable_location(asset).await? {
            return Ok(Some(Readable {
                library: root.library_id,
                sha256,
                format,
                source: Source::Storage(Box::new(root), relative),
            }));
        }
        Ok(self
            .offline_readable(asset)
            .await?
            .map(|(library, sha256, format, file)| Readable {
                library,
                sha256,
                format,
                source: Source::Offline(file),
            }))
    }

    /// Like [`App::readable`], or an error naming the asset as unavailable.
    pub(crate) async fn require_readable(&self, asset: AssetId) -> AppResult<Readable> {
        self.readable(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this asset".into()))
    }

    async fn offline_readable(&self, asset: AssetId) -> AppResult<Option<(LibraryId, String, MediaFormat, PathBuf)>> {
        let Some((library, sha256, format)) = self.inner.catalog.offline_original(asset).await? else {
            return Ok(None);
        };
        if !valid_sha(&sha256) {
            return Ok(None);
        }
        let file = self.offline_file(&sha256);
        Ok(tokio::fs::try_exists(&file)
            .await
            .unwrap_or(false)
            .then_some((library, sha256, format, file)))
    }

    /// A local file of the original: from storage (downloaded if needed), or
    /// the offline copy when the storage cannot be reached.
    pub(crate) async fn original_file(&self, asset: AssetId, readable: &Readable) -> AppResult<PathBuf> {
        match &readable.source {
            Source::Offline(file) => Ok(file.clone()),
            Source::Storage(root, relative) => match self.inner.storage.local_file(root, relative).await {
                Ok(file) => Ok(file),
                Err(err @ AppError::Unavailable(_)) => match self.offline_readable(asset).await? {
                    Some((_, _, _, file)) => Ok(file),
                    None => Err(err),
                },
                Err(err) => Err(err),
            },
        }
    }

    // ----- pins ---------------------------------------------------------------------

    /// Pins or unpins media and albums, then brings the offline store up to
    /// date in the background.
    pub async fn pin_offline(&self, library: LibraryId, request: OfflinePinRequest) -> AppResult<OfflineStatus> {
        self.require_library(library).await?;
        if request.assets.is_empty() && request.albums.is_empty() {
            return Err(AppError::InvalidInput("choose media or albums".into()));
        }
        if request.assets.len() + request.albums.len() > MAX_PIN_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "at most {MAX_PIN_ITEMS} media and albums at once"
            )));
        }
        self.require_own(library, &request.assets, &request.albums).await?;
        self.inner
            .catalog
            .set_offline_pins(library, &request.assets, &request.albums, request.pinned)
            .await?;
        self.request_offline_sync(library);
        self.publish_assets(library, request.assets.clone());
        self.offline_status(library).await
    }

    pub async fn offline_status(&self, library: LibraryId) -> AppResult<OfflineStatus> {
        self.require_library(library).await?;
        let wanted = self.inner.catalog.offline_wanted(Some(library)).await?;
        let on_disk = self.roots_on_store_disk(&wanted).await;
        let mut status = OfflineStatus {
            pinned_media: wanted.len() as u64,
            pinned_albums: self.inner.catalog.pinned_albums(library).await?,
            ..OfflineStatus::default()
        };
        for item in &wanted {
            if item.stored {
                status.stored_media += 1;
                status.stored_bytes += item.size_bytes;
            } else if item.local_roots.iter().any(|r| on_disk.contains(r)) {
                status.on_this_disk += 1;
            } else {
                status.waiting_media += 1;
                status.waiting_bytes += item.size_bytes;
                if self.inner.catalog.readable_location(item.asset).await?.is_none() {
                    status.unreachable_media += 1;
                }
            }
        }
        let dir = self.offline_dir();
        let probe = if tokio::fs::try_exists(&dir).await.unwrap_or(false) {
            dir
        } else {
            self.inner.config.cache_dir.clone()
        };
        status.free_bytes = self.inner.storage.free_space(&probe).await.ok().flatten();
        status.last_sync = self
            .inner
            .catalog
            .list_jobs(library, 100)
            .await?
            .into_iter()
            .find(|j| j.kind == JobKind::OfflineSync);
        Ok(status)
    }

    pub async fn offline_state(&self, asset: AssetId) -> AppResult<OfflineState> {
        self.inner.catalog.offline_state(asset).await
    }

    /// Filesystem roots of the pinned media that are on the disk of the
    /// offline store: their copies are as available as an offline copy.
    async fn roots_on_store_disk(&self, wanted: &[OfflineWanted]) -> HashSet<StorageRootId> {
        let ids: HashSet<StorageRootId> = wanted.iter().flat_map(|w| w.local_roots.iter().copied()).collect();
        let mut found = HashSet::new();
        let store = self.inner.config.cache_dir.clone();
        for id in ids {
            if let Ok(Some(root)) = self.inner.catalog.get_storage_root(id).await
                && root.provider == ProviderKind::Filesystem
                && same_disk(Path::new(&root.location), &store).await
            {
                found.insert(id);
            }
        }
        found
    }

    // ----- sync ---------------------------------------------------------------------

    /// Starts a sync of the offline store for a library, unless one is
    /// running: that one is then asked to run once more.
    pub fn request_offline_sync(&self, library: LibraryId) {
        if let Ok(mut wanted) = self.inner.offline_wanted.lock() {
            wanted.insert(library);
        }
        let app = self.clone();
        tokio::spawn(async move { app.drain_offline_syncs().await });
    }

    /// Syncs every library with pins (at startup).
    pub async fn resume_offline_syncs(&self) -> AppResult<()> {
        for library in self.inner.catalog.libraries_with_pins().await? {
            self.request_offline_sync(library);
        }
        Ok(())
    }

    /// Runs the requested syncs one after another (one at a time).
    async fn drain_offline_syncs(&self) {
        let Ok(_one) = self.inner.offline_lock.try_lock() else {
            return;
        };
        loop {
            let next = self.inner.offline_wanted.lock().ok().and_then(|mut w| {
                let first = w.iter().next().copied();
                first.inspect(|l| {
                    w.remove(l);
                })
            });
            let Some(library) = next else { break };
            if let Err(err) = self.sync_offline(library).await {
                tracing::warn!(%library, error = %err, "offline sync could not start");
            }
        }
    }

    /// Starts a sync now, as a job (the «Sync now» button).
    pub async fn start_offline_sync(&self, library: LibraryId) -> AppResult<OfflineStatus> {
        self.require_library(library).await?;
        self.request_offline_sync(library);
        self.offline_status(library).await
    }

    async fn sync_offline(&self, library: LibraryId) -> AppResult<()> {
        let job = Job {
            id: JobId::new(),
            kind: JobKind::OfflineSync,
            library_id: library,
            storage_root_id: None,
            status: JobStatus::Running,
            discovered: 0,
            processed: 0,
            added: 0,
            updated: 0,
            unchanged: 0,
            missing: 0,
            error_count: 0,
            warning_count: 0,
            message: None,
            created_at: OffsetDateTime::now_utc(),
            finished_at: None,
        };
        self.inner.catalog.create_job(&job).await?;
        self.publish_job(job.id).await;
        let cancel = self.register_job(job.id)?;
        let mut progress = JobProgress::default();
        let result = self.run_offline_sync(library, job.id, &cancel, &mut progress).await;
        self.unregister_job(job.id);
        let (status, message) = match result {
            Ok(()) if cancel.is_cancelled() => (JobStatus::Cancelled, None),
            Ok(()) if progress.error_count > 0 => (JobStatus::CompletedWithErrors, None),
            Ok(()) => (JobStatus::Succeeded, None),
            Err(err) => (JobStatus::Failed, Some(err.to_string())),
        };
        let _ = self
            .inner
            .catalog
            .finish_job(job.id, status, &progress, message.as_deref())
            .await;
        self.publish_job(job.id).await;
        Ok(())
    }

    async fn run_offline_sync(
        &self,
        library: LibraryId,
        job: JobId,
        cancel: &tokio_util::sync::CancellationToken,
        progress: &mut JobProgress,
    ) -> AppResult<()> {
        let inner = &self.inner;
        let dir = self.offline_dir();
        // Leftovers of an interrupted sync go; the work area must exist.
        let staging = dir.join(".imgstow").join("staging");
        let _ = tokio::fs::remove_dir_all(&staging).await;
        tokio::fs::create_dir_all(&staging).await.map_err(AppError::internal)?;
        self.remove_unneeded_offline_copies().await?;
        let store = self.offline_root(library);

        let wanted = inner.catalog.offline_wanted(Some(library)).await?;
        let on_disk = self.roots_on_store_disk(&wanted).await;
        let mut seen = HashSet::new();
        let todo: Vec<&OfflineWanted> = wanted
            .iter()
            .filter(|w| !w.stored && valid_sha(&w.sha256) && !w.local_roots.iter().any(|r| on_disk.contains(r)))
            .filter(|w| seen.insert(w.sha256.clone()))
            .collect();
        progress.discovered = todo.len() as u64;
        progress.unchanged = wanted.iter().filter(|w| w.stored).count() as u64;
        let _ = inner.catalog.update_job_progress(job, progress).await;
        self.publish_job(job).await;

        let mut last_report = Instant::now();
        let mut changed = Vec::new();
        for item in todo {
            if cancel.is_cancelled() {
                break;
            }
            match self.store_offline_copy(&store, item).await {
                Ok(true) => {
                    progress.added += 1;
                    changed.push(item.asset);
                }
                Ok(false) => {
                    progress.missing += 1;
                    progress.warning_count += 1;
                    let _ = inner
                        .catalog
                        .add_job_issue(
                            job,
                            IssueSeverity::Warning,
                            &item.asset.to_string(),
                            "no reachable copy right now; it is stored at the next sync",
                        )
                        .await;
                }
                Err(err @ AppError::Conflict(_)) => {
                    // Not enough space: stop, nothing else fits either.
                    progress.error_count += 1;
                    return Err(err);
                }
                Err(err) => {
                    progress.error_count += 1;
                    let _ = inner
                        .catalog
                        .add_job_issue(job, IssueSeverity::Error, &item.asset.to_string(), &err.to_string())
                        .await;
                }
            }
            progress.processed += 1;
            if last_report.elapsed() >= PROGRESS_INTERVAL {
                let _ = inner.catalog.update_job_progress(job, progress).await;
                self.publish_job(job).await;
                self.publish_assets(library, std::mem::take(&mut changed));
                last_report = Instant::now();
            }
        }
        self.publish_assets(library, changed);
        Ok(())
    }

    /// Copies one original into the offline store, checked against its
    /// SHA-256. `Ok(false)` when no copy can be read right now.
    async fn store_offline_copy(&self, store: &StorageRoot, item: &OfflineWanted) -> AppResult<bool> {
        let inner = &self.inner;
        let Some((root, relative, _, _)) = inner.catalog.readable_location(item.asset).await? else {
            return Ok(false);
        };
        if let Some(free) = inner.storage.free_space(&self.offline_dir()).await?
            && free < item.size_bytes.saturating_add(FREE_RESERVE_BYTES)
        {
            return Err(AppError::Conflict(format!(
                "not enough space for offline copies: {} free, {} needed for the next one",
                gigabytes(free),
                gigabytes(item.size_bytes.saturating_add(FREE_RESERVE_BYTES))
            )));
        }
        let staging = JobId::new().to_string();
        let sha = match inner.storage.stage_copy(&root, &relative, store, &staging).await {
            Ok(sha) => sha,
            Err(AppError::Unavailable(_)) => {
                let _ = inner.storage.discard_staged(store, &staging).await;
                return Ok(false);
            }
            Err(err) => {
                let _ = inner.storage.discard_staged(store, &staging).await;
                return Err(err);
            }
        };
        if sha != item.sha256 {
            let _ = inner.storage.discard_staged(store, &staging).await;
            return Err(AppError::InvalidInput(format!(
                "'{}' no longer matches the catalog; rescan its storage",
                relative.as_str()
            )));
        }
        let target = RelativeMediaPath::new(format!("{}/{}", &sha[..2], sha)).map_err(AppError::internal)?;
        match inner.storage.publish_staged(store, &staging, &target).await {
            Ok(()) => {}
            // The same content is there already (content-addressed).
            Err(AppError::Conflict(_)) => {
                let _ = inner.storage.discard_staged(store, &staging).await;
            }
            Err(err) => {
                let _ = inner.storage.discard_staged(store, &staging).await;
                return Err(err);
            }
        }
        inner.catalog.record_offline_copy(&item.sha256, item.size_bytes).await?;
        Ok(true)
    }

    /// Removes offline copies no library wants any more, and leftovers of
    /// interrupted copies.
    async fn remove_unneeded_offline_copies(&self) -> AppResult<()> {
        let inner = &self.inner;
        let wanted = inner.catalog.offline_wanted(None).await?;
        let on_disk = self.roots_on_store_disk(&wanted).await;
        let keep: HashSet<&str> = wanted
            .iter()
            .filter(|w| !w.local_roots.iter().any(|r| on_disk.contains(r)))
            .map(|w| w.sha256.as_str())
            .collect();
        let stored = inner.catalog.offline_copies().await?;
        let mut known = HashSet::new();
        for sha in &stored {
            if keep.contains(sha.as_str()) {
                known.insert(sha.clone());
            } else if valid_sha(sha) {
                // The row goes first: a crash leaves a stray file, never a
                // row without its file.
                inner.catalog.forget_offline_copy(sha).await?;
                let _ = tokio::fs::remove_file(self.offline_file(sha)).await;
            }
        }
        // Stray files: interrupted copies, or a row that was forgotten.
        let dir = self.offline_dir();
        let strays = tokio::task::spawn_blocking(move || {
            let mut strays = Vec::new();
            for shard in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if shard.file_name() == ".imgstow" {
                    continue;
                }
                for entry in std::fs::read_dir(shard.path()).into_iter().flatten().flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !known.contains(&name) {
                        strays.push(entry.path());
                    }
                }
            }
            strays
        })
        .await
        .map_err(AppError::internal)?;
        for stray in strays {
            let _ = tokio::fs::remove_file(stray).await;
        }
        Ok(())
    }
}

fn valid_sha(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn gigabytes(n: u64) -> String {
    format!("{:.1} GB", n as f64 / 1e9)
}

/// Whether two paths are on the same disk (device). Unknown elsewhere than
/// on Unix: then every pinned medium gets an offline copy.
async fn same_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (tokio::fs::metadata(a).await, tokio::fs::metadata(b).await) {
            (Ok(x), Ok(y)) => x.dev() == y.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

/// Requests and bytes measured for one storage root since the start.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RootUsage {
    pub root_id: StorageRootId,
    pub display_name: String,
    #[serde(flatten)]
    pub usage: crate::ports::StorageUsage,
}

impl App {
    /// Measured requests and bytes per storage root of a library (STO-03),
    /// for the roots whose provider counts them (S3).
    pub async fn storage_usage(&self, library: LibraryId) -> AppResult<Vec<RootUsage>> {
        Ok(self
            .list_storage_roots(library)
            .await?
            .into_iter()
            .filter_map(|root| {
                self.inner.storage.usage(&root).map(|usage| RootUsage {
                    root_id: root.id,
                    display_name: root.display_name.clone(),
                    usage,
                })
            })
            .collect())
    }
}
