//! Application service: the single entry point used by all hosts.

use crate::error::{AppError, AppResult};
use crate::model::*;
use crate::ports::{CatalogRepository, MetadataReader, StorageProvider, ThumbnailRenderer};
use imgstow_domain::{
    AccessMode, AlbumId, AlbumName, AssetId, Availability, JobId, JobStatus, LibraryId, StorageRootId,
};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

/// Which folders a client may register as referenced storage roots.
#[derive(Debug, Clone)]
pub enum FolderPolicy {
    /// Desktop: the local OS user may reference any folder they can read.
    AnyLocalFolder,
    /// Server: only folders below operator-configured media roots.
    AllowList(Vec<PathBuf>),
}

/// Shortest and longest interval of automatic rescans, in minutes.
pub const AUTO_SCAN_MIN_MINUTES: u32 = 5;
pub const AUTO_SCAN_MAX_MINUTES: u32 = 7 * 24 * 60;
/// How often due automatic rescans are looked for.
const AUTO_SCAN_TICK: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub folder_policy: FolderPolicy,
    /// Directory for regenerable derivatives (thumbnails).
    pub cache_dir: PathBuf,
    /// Maximum number of concurrent thumbnail renders.
    pub thumbnail_concurrency: usize,
    /// Maximum number of files a scan hashes and reads metadata of at the same time.
    pub scan_concurrency: usize,
    /// The thumbnail cache is kept below this size, least recently used first
    /// (0: no limit; ADR 0025).
    pub cache_budget_bytes: u64,
    /// Staging folder for browser uploads (ADR 0030); `None`: no uploads.
    pub upload_dir: Option<PathBuf>,
}

pub(crate) struct Inner {
    pub(crate) catalog: Arc<dyn CatalogRepository>,
    pub(crate) storage: Arc<dyn StorageProvider>,
    pub(crate) metadata: Arc<dyn MetadataReader>,
    pub(crate) renderer: Arc<dyn ThumbnailRenderer>,
    pub(crate) config: AppConfig,
    pub(crate) running: Mutex<HashMap<JobId, CancellationToken>>,
    /// Running jobs asked to pause (their token is cancelled too).
    pub(crate) pausing: Mutex<std::collections::HashSet<JobId>>,
    pub(crate) thumbnail_slots: Arc<Semaphore>,
    pub(crate) metrics: crate::metrics::Metrics,
    /// Folders for backups besides the folder policy (ADR 0061).
    pub(crate) backup_roots: std::sync::OnceLock<Vec<PathBuf>>,
    /// Storage the operator provides to this installation (ADR 0065).
    pub(crate) provided_storage: std::sync::OnceLock<crate::s3::ProvidedStorage>,
    /// Renders since the cache size was last checked; a check is running when
    /// `cache_check` is set.
    pub(crate) renders_since_check: std::sync::atomic::AtomicU64,
    pub(crate) cache_check: std::sync::atomic::AtomicBool,
    pub(crate) events: tokio::sync::broadcast::Sender<crate::events::AppEvent>,
    /// Cancelled when the host shuts down: ends open event streams, which would
    /// otherwise keep a graceful shutdown waiting forever.
    pub(crate) events_closed: CancellationToken,
    /// One sidecar sync at a time (ADR 0038); `sidecar_wanted` asks for another.
    pub(crate) sidecar_lock: tokio::sync::Mutex<()>,
    pub(crate) sidecar_wanted: std::sync::atomic::AtomicBool,
    /// One hashing pass for similar photos at a time (ADR 0039); `similar_wanted` asks for another.
    pub(crate) similar_lock: tokio::sync::Mutex<()>,
    pub(crate) similar_wanted: std::sync::atomic::AtomicBool,
    /// Origin of the chosen map tiles (ADR 0040), for the security policy.
    pub(crate) tile_origin: std::sync::RwLock<Option<String>>,
    /// Changes whenever groups of similar photos may have changed.
    pub(crate) similar_generation: std::sync::atomic::AtomicU64,
    /// Groups per library and level, with the generation they were made at.
    pub(crate) similar_cache: Mutex<HashMap<(LibraryId, crate::model::SimilarLevel), crate::similar::CachedClusters>>,
    /// Converted video previews queued, running or failed for a passing
    /// reason, by library and content (ADR 0042).
    pub(crate) video_previews: Mutex<HashMap<String, crate::video_preview::Conversion>>,
    /// One video conversion at a time.
    pub(crate) video_slots: Arc<Semaphore>,
    /// One offline sync at a time (ADR 0050); `offline_wanted` holds the
    /// libraries waiting for one.
    pub(crate) offline_lock: tokio::sync::Mutex<()>,
    pub(crate) offline_wanted: Mutex<std::collections::HashSet<LibraryId>>,
}

/// Cloneable handle to the application.
#[derive(Clone)]
pub struct App {
    pub(crate) inner: Arc<Inner>,
}

pub const MAX_LIBRARY_NAME_CHARS: usize = 120;

impl App {
    pub fn new(
        catalog: Arc<dyn CatalogRepository>,
        storage: Arc<dyn StorageProvider>,
        metadata: Arc<dyn MetadataReader>,
        renderer: Arc<dyn ThumbnailRenderer>,
        config: AppConfig,
    ) -> Self {
        let slots = config.thumbnail_concurrency.max(1);
        Self {
            inner: Arc::new(Inner {
                catalog,
                storage,
                metadata,
                renderer,
                config,
                running: Mutex::new(HashMap::new()),
                pausing: Mutex::new(std::collections::HashSet::new()),
                thumbnail_slots: Arc::new(Semaphore::new(slots)),
                metrics: crate::metrics::Metrics::default(),
                backup_roots: std::sync::OnceLock::new(),
                provided_storage: std::sync::OnceLock::new(),
                renders_since_check: std::sync::atomic::AtomicU64::new(0),
                cache_check: std::sync::atomic::AtomicBool::new(false),
                events: tokio::sync::broadcast::channel(crate::events::EVENT_BUFFER).0,
                events_closed: CancellationToken::new(),
                sidecar_lock: tokio::sync::Mutex::new(()),
                sidecar_wanted: std::sync::atomic::AtomicBool::new(false),
                similar_lock: tokio::sync::Mutex::new(()),
                similar_wanted: std::sync::atomic::AtomicBool::new(false),
                tile_origin: std::sync::RwLock::new(None),
                similar_generation: std::sync::atomic::AtomicU64::new(0),
                similar_cache: Mutex::new(HashMap::new()),
                video_previews: Mutex::new(HashMap::new()),
                video_slots: Arc::new(Semaphore::new(1)),
                offline_lock: tokio::sync::Mutex::new(()),
                offline_wanted: Mutex::new(std::collections::HashSet::new()),
            }),
        }
    }

    /// Recovery after start: jobs of a previous process that did not finish are
    /// marked as interrupted. Scans are idempotent and can simply be re-run.
    pub async fn recover(&self) -> AppResult<u64> {
        let n = self.inner.catalog.mark_stale_jobs_interrupted().await?;
        if n > 0 {
            tracing::warn!(count = n, "marked jobs of a previous run as interrupted");
        }
        // Sidecars a stop cut off are written now (ADR 0038).
        self.request_sidecar_sync();
        // The map's tile provider, for the page's security policy (ADR 0040).
        if let Err(err) = self.load_tile_origin().await {
            tracing::warn!(error = %err, "reading the map settings failed");
        }
        // Photos not compared yet (ADR 0039).
        self.request_similar_hashing();
        // Imports: drop interrupted plans, bring interrupted copies to a
        // consistent state (journal, CAT-05).
        match self.recover_imports().await {
            Ok(0) => {}
            Ok(count) => tracing::warn!(count, "recovered interrupted imports"),
            Err(err) => tracing::error!(error = %err, "import recovery failed"),
        }
        // Extracted Takeout archives of imports that are over (ADR 0051).
        match self.sweep_extracted().await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "removed extracted Takeout archives"),
            Err(err) => tracing::warn!(error = %err, "removing extracted Takeout archives failed"),
        }
        // Transfers: the same for copies to other storage (ADR 0049).
        match self.recover_transfers().await {
            Ok(0) => {}
            Ok(count) => tracing::warn!(count, "recovered interrupted transfers"),
            Err(err) => tracing::error!(error = %err, "transfer recovery failed"),
        }
        // Offline copies: bring the store up to date with the pins (ADR 0050).
        if let Err(err) = self.resume_offline_syncs().await {
            tracing::warn!(error = %err, "offline sync could not start");
        }
        // Deletions from managed folders cut off by the stop.
        match self.recover_file_deletions().await {
            Ok(0) => {}
            Ok(count) => tracing::warn!(count, "closed interrupted file deletions"),
            Err(err) => tracing::error!(error = %err, "closing interrupted file deletions failed"),
        }
        // Uploads whose import is over or that were abandoned.
        if let Err(err) = self.clean_uploads(OffsetDateTime::now_utc()).await {
            tracing::warn!(error = %err, "cleaning up uploads failed");
        }
        // Exports: remove the unfinished folders of interrupted exports.
        match self.recover_exports().await {
            Ok(0) => {}
            Ok(count) => tracing::warn!(count, "removed unfinished exports"),
            Err(err) => tracing::error!(error = %err, "export recovery failed"),
        }
        // Media past their trash retention are removed now and every few hours.
        self.spawn_trash_expiry();
        Ok(n)
    }

    pub fn config(&self) -> &AppConfig {
        &self.inner.config
    }

    /// Runtime metrics since the start (PERF-05).
    pub fn metrics(&self) -> crate::metrics::MetricsReport {
        let config = &self.inner.config;
        self.inner.metrics.report(
            crate::metrics::Limits {
                scan_workers: config.scan_concurrency.max(1),
                thumbnail_workers: config.thumbnail_concurrency.max(1),
                cache_budget_bytes: config.cache_budget_bytes,
            },
            self.inner.catalog.round_trips(),
        )
    }

    // ----- libraries -------------------------------------------------------

    pub async fn create_library(&self, name: &str) -> AppResult<Library> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_LIBRARY_NAME_CHARS || name.chars().any(char::is_control) {
            return Err(AppError::InvalidInput(format!(
                "library name must be 1 to {MAX_LIBRARY_NAME_CHARS} characters without control characters"
            )));
        }
        let library = Library {
            id: LibraryId::new(),
            name: name.to_owned(),
            trash_retention_days: crate::trash::DEFAULT_TRASH_RETENTION_DAYS,
            created_at: OffsetDateTime::now_utc(),
            role: None,
        };
        self.inner.catalog.create_library(&library).await?;
        self.inner
            .catalog
            .append_audit(
                "library.create",
                &library.id.to_string(),
                json!({ "name": library.name }),
            )
            .await?;
        Ok(library)
    }

    pub async fn list_libraries(&self) -> AppResult<Vec<Library>> {
        self.inner.catalog.list_libraries().await
    }

    pub(crate) async fn require_library(&self, id: LibraryId) -> AppResult<Library> {
        self.inner
            .catalog
            .get_library(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("library {id}")))
    }

    // ----- storage roots ---------------------------------------------------

    /// Registers an existing folder as a referenced, read-only storage root.
    /// Originals below it are never modified, moved or deleted.
    pub async fn add_referenced_folder(&self, library: LibraryId, location: &str) -> AppResult<StorageRoot> {
        self.require_library(library).await?;
        let canonical = self.inner.storage.resolve_folder(location).await?;
        self.check_folder_policy(&canonical)?;
        self.check_no_overlap(library, &canonical).await?;

        let location = canonical
            .to_str()
            .ok_or_else(|| AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into()))?
            .to_owned();
        let display_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&location)
            .to_owned();
        let root = StorageRoot {
            id: StorageRootId::new(),
            library_id: library,
            provider: ProviderKind::Filesystem,
            location,
            display_name,
            access_mode: AccessMode::ReadOnly,
            availability: Availability::Online,
            created_at: OffsetDateTime::now_utc(),
            last_scan_at: None,
            scan_filter: imgstow_domain::ScanFilter::default(),
            auto_scan_minutes: None,
            connection: None,
        };
        self.inner.catalog.insert_storage_root(&root).await?;
        self.inner
            .catalog
            .append_audit(
                "storage_root.add",
                &root.id.to_string(),
                json!({ "library": library.to_string(), "provider": "filesystem", "access_mode": "read_only" }),
            )
            .await?;
        Ok(root)
    }

    /// A new storage root must not be, contain or lie inside an existing one.
    pub(crate) async fn check_no_overlap(&self, library: LibraryId, canonical: &Path) -> AppResult<()> {
        let existing = self.inner.catalog.list_storage_roots(library).await?;
        for root in existing.iter().filter(|r| r.provider == ProviderKind::Filesystem) {
            let other = Path::new(&root.location);
            if other == canonical {
                return Err(AppError::Conflict("this folder is already part of the library".into()));
            }
            if canonical.starts_with(other) || other.starts_with(canonical) {
                return Err(AppError::Conflict(format!(
                    "folder overlaps with the existing folder '{}'; nested folders would catalog files twice",
                    root.display_name
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn check_folder_policy(&self, canonical: &Path) -> AppResult<()> {
        match &self.inner.config.folder_policy {
            FolderPolicy::AnyLocalFolder => Ok(()),
            FolderPolicy::AllowList(allowed) => {
                if allowed.iter().any(|a| canonical.starts_with(a)) {
                    Ok(())
                } else {
                    Err(AppError::Forbidden(
                        "this folder is outside the media folders configured for this server".into(),
                    ))
                }
            }
        }
    }

    pub async fn list_storage_roots(&self, library: LibraryId) -> AppResult<Vec<StorageRoot>> {
        self.require_library(library).await?;
        self.inner.catalog.list_storage_roots(library).await
    }

    pub fn storage_capabilities(&self, root: &StorageRoot) -> crate::ports::StorageCapabilities {
        self.inner.storage.capabilities(root.access_mode)
    }

    // ----- jobs ------------------------------------------------------------

    /// Starts an incremental scan of a storage root as a durable job.
    pub async fn start_scan(&self, root_id: StorageRootId) -> AppResult<Job> {
        let root = self
            .inner
            .catalog
            .get_storage_root(root_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("storage root {root_id}")))?;
        if let Some(active) = self.inner.catalog.active_job_for_root(root_id).await? {
            return Err(AppError::Conflict(format!(
                "a scan of this folder is already running (job {active})"
            )));
        }
        // A new scan replaces a paused one (which could no longer be resumed).
        if let Some(latest) = self.inner.catalog.latest_scan_job(root_id).await?
            && latest.status == JobStatus::Paused
        {
            self.inner
                .catalog
                .close_paused_job(latest.id, "replaced by a new scan")
                .await?;
            self.publish_job(latest.id).await;
        }
        let job = Job {
            id: JobId::new(),
            kind: JobKind::Scan,
            library_id: root.library_id,
            storage_root_id: Some(root.id),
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
        self.spawn_scan(job.id, root, None)?;
        Ok(job)
    }

    /// Runs a scan job in the background; `resume` carries the counts of the
    /// job so far when it continues a paused or interrupted scan.
    fn spawn_scan(&self, job: JobId, root: StorageRoot, resume: Option<JobProgress>) -> AppResult<()> {
        let cancel = CancellationToken::new();
        self.inner
            .running
            .lock()
            .map_err(|_| AppError::internal("job registry poisoned"))?
            .insert(job, cancel.clone());
        let app = self.clone();
        tokio::spawn(async move {
            crate::scan::run_scan(app.clone(), job, root, cancel, resume).await;
            // The job counts as ended before this; `resume_scan` waits for it.
            if let Ok(mut running) = app.inner.running.lock() {
                if let Ok(mut pausing) = app.inner.pausing.lock() {
                    pausing.remove(&job);
                }
                running.remove(&job);
            }
        });
        Ok(())
    }

    /// Pauses a running scan. It stops soon and keeps what it cataloged; see
    /// [`App::resume_scan`].
    pub async fn pause_job(&self, id: JobId) -> AppResult<Job> {
        let job = self.get_job(id).await?;
        if job.kind != JobKind::Scan {
            return Err(AppError::InvalidInput("only scans can be paused".into()));
        }
        let ended = || AppError::Conflict(format!("job is already {}", job.status.as_str()));
        if job.status.is_terminal() {
            return Err(ended());
        }
        {
            let poisoned = |_| AppError::internal("job registry poisoned");
            let running = self.inner.running.lock().map_err(poisoned)?;
            let token = running.get(&id).ok_or_else(ended)?;
            let mut pausing = self
                .inner
                .pausing
                .lock()
                .map_err(|_| AppError::internal("job registry poisoned"))?;
            pausing.insert(id);
            token.cancel();
        }
        self.get_job(id).await
    }

    /// Continues a paused or interrupted scan as the same job: files it has
    /// already seen are skipped, so it goes on where it stopped (ADR 0024).
    pub async fn resume_scan(&self, id: JobId) -> AppResult<Job> {
        let job = self.get_job(id).await?;
        if job.kind != JobKind::Scan {
            return Err(AppError::InvalidInput("only scans can be resumed".into()));
        }
        if !matches!(job.status, JobStatus::Paused | JobStatus::Interrupted) {
            return Err(AppError::Conflict(format!(
                "a {} scan cannot be resumed",
                job.status.as_str()
            )));
        }
        // The task of a job ends a moment after the job counts as paused.
        // Started before that, the new task would lose its registration to
        // the old one's cleanup and could not be stopped any more.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while self
            .inner
            .running
            .lock()
            .map_err(|_| AppError::internal("job registry poisoned"))?
            .contains_key(&id)
        {
            if tokio::time::Instant::now() >= deadline {
                return Err(AppError::Conflict("the scan is still stopping; try again".into()));
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let root_id = job
            .storage_root_id
            .ok_or_else(|| AppError::internal("scan job without a folder"))?;
        let root = self.require_root(root_id).await?;
        if let Some(active) = self.inner.catalog.active_job_for_root(root_id).await? {
            return Err(AppError::Conflict(format!(
                "a scan of this folder is already running (job {active})"
            )));
        }
        if self.inner.catalog.latest_scan_job(root_id).await?.map(|j| j.id) != Some(id) {
            return Err(AppError::Conflict(
                "the folder was scanned again since; start a new scan instead".into(),
            ));
        }
        self.inner.catalog.reopen_job(id).await?;
        let progress = JobProgress {
            added: job.added,
            updated: job.updated,
            unchanged: job.unchanged,
            error_count: job.error_count,
            warning_count: job.warning_count,
            ..JobProgress::default()
        };
        self.publish_job(id).await;
        self.spawn_scan(id, root, Some(progress))?;
        self.inner
            .catalog
            .append_audit("scan.resume", &root_id.to_string(), json!({ "job": id.to_string() }))
            .await?;
        self.get_job(id).await
    }

    /// Sets how often a folder is rescanned automatically (ADR 0026): every
    /// 5 to 10080 minutes, or `None` for manual scans only.
    pub async fn set_auto_scan(&self, root_id: StorageRootId, minutes: Option<u32>) -> AppResult<StorageRoot> {
        if minutes.is_some_and(|m| !(AUTO_SCAN_MIN_MINUTES..=AUTO_SCAN_MAX_MINUTES).contains(&m)) {
            return Err(AppError::InvalidInput(format!(
                "automatic rescans run every {AUTO_SCAN_MIN_MINUTES} to {AUTO_SCAN_MAX_MINUTES} minutes"
            )));
        }
        self.require_root(root_id).await?;
        self.inner.catalog.set_auto_scan(root_id, minutes).await?;
        self.inner
            .catalog
            .append_audit("folder.auto_scan", &root_id.to_string(), json!({ "minutes": minutes }))
            .await?;
        self.require_root(root_id).await
    }

    /// Starts the automatic rescans that are due at `now` and returns their
    /// jobs. A folder is due when its newest scan started at least its interval
    /// ago (or it was never scanned). A running scan, or a paused one (the user
    /// stopped it on purpose), is left alone; so is a folder that was offline
    /// at its last attempt, until the next interval.
    pub async fn start_due_scans(&self, now: OffsetDateTime) -> AppResult<Vec<Job>> {
        let mut started = Vec::new();
        for root in self.inner.catalog.auto_scan_roots().await? {
            let Some(minutes) = root.auto_scan_minutes else {
                continue;
            };
            let latest = self.inner.catalog.latest_scan_job(root.id).await?;
            let due = match &latest {
                None => true,
                Some(job) if job.status == JobStatus::Paused || !job.status.is_terminal() => false,
                Some(job) => job.created_at + time::Duration::minutes(i64::from(minutes)) <= now,
            };
            if !due {
                continue;
            }
            match self.start_scan(root.id).await {
                Ok(job) => {
                    tracing::info!(folder = %root.display_name, job = %job.id, "automatic rescan started");
                    started.push(job);
                }
                // Started by someone else in the meantime.
                Err(AppError::Conflict(_)) => {}
                Err(err) => tracing::warn!(folder = %root.display_name, error = %err, "automatic rescan not started"),
            }
        }
        Ok(started)
    }

    /// Runs [`App::start_due_scans`] every minute until `stop` is cancelled.
    pub fn spawn_auto_scans(&self, stop: CancellationToken) {
        let app = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(AUTO_SCAN_TICK);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    () = stop.cancelled() => break,
                    _ = tick.tick() => {
                        if let Err(err) = app.start_due_scans(OffsetDateTime::now_utc()).await {
                            tracing::warn!(error = %err, "checking for automatic rescans failed");
                        }
                        if let Err(err) = app.clean_uploads(OffsetDateTime::now_utc()).await {
                            tracing::warn!(error = %err, "cleaning up uploads failed");
                        }
                    }
                }
            }
        });
    }

    /// Replaces the filter rules of a folder; the next scan applies them.
    pub async fn set_scan_filter(
        &self,
        root_id: StorageRootId,
        filter: imgstow_domain::ScanFilter,
    ) -> AppResult<StorageRoot> {
        self.require_root(root_id).await?;
        let filter = filter.normalized().map_err(|e| AppError::InvalidInput(e.to_string()))?;
        self.inner.catalog.set_scan_filter(root_id, &filter).await?;
        self.inner
            .catalog
            .append_audit(
                "folder.filter",
                &root_id.to_string(),
                json!({ "include": filter.include.len(), "exclude": filter.exclude.len() }),
            )
            .await?;
        self.require_root(root_id).await
    }

    pub async fn cancel_job(&self, id: JobId) -> AppResult<Job> {
        let token = self
            .inner
            .running
            .lock()
            .map_err(|_| AppError::internal("job registry poisoned"))?
            .get(&id)
            .cloned();
        match token {
            Some(token) => token.cancel(),
            None => {
                let job = self.get_job(id).await?;
                if job.status.is_terminal() {
                    return Err(AppError::Conflict(format!("job is already {}", job.status.as_str())));
                }
            }
        }
        self.get_job(id).await
    }

    pub async fn get_job(&self, id: JobId) -> AppResult<Job> {
        self.inner
            .catalog
            .get_job(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("job {id}")))
    }

    pub async fn job_issues(&self, id: JobId, limit: u32) -> AppResult<Vec<JobItemIssue>> {
        self.get_job(id).await?;
        self.inner.catalog.list_job_issues(id, limit.clamp(1, 1000)).await
    }

    pub async fn list_jobs(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Job>> {
        self.require_library(library).await?;
        self.inner.catalog.list_jobs(library, limit.clamp(1, 200)).await
    }

    // ----- assets ----------------------------------------------------------

    /// A page of a library's timeline.
    pub async fn list_assets(
        &self,
        library: LibraryId,
        filter: TimelineFilter,
        start: PageStart,
        limit: u32,
    ) -> AppResult<AssetPage> {
        let filter = self.check_timeline_filter(library, filter).await?;
        if let PageStart::Day { day, .. } = &start {
            if filter.order == TimelineOrder::Manual {
                if !day.is_empty() {
                    return Err(AppError::InvalidInput(
                        "the manual order has one group, day \"\"".into(),
                    ));
                }
            } else if !is_capture_day(day) {
                return Err(AppError::InvalidInput("day must be YYYY-MM-DD".into()));
            }
        }
        self.inner
            .catalog
            .list_assets(library, &filter, &start, limit.clamp(1, 500))
            .await
    }

    /// Days with media and their counts, for group headers and random access.
    pub async fn timeline(&self, library: LibraryId, filter: TimelineFilter) -> AppResult<Timeline> {
        let filter = self.check_timeline_filter(library, filter).await?;
        let days = self.inner.catalog.timeline_days(library, &filter).await?;
        Ok(Timeline {
            total: days.iter().map(|d| d.count).sum(),
            days,
        })
    }

    /// Changes ratings, favourites, flags and tags of several assets in one
    /// transaction. Each item carries the revision the client saw; assets
    /// changed since then are reported as conflicts and left untouched.
    pub async fn update_assets(
        &self,
        library: LibraryId,
        items: Vec<AssetVersion>,
        changes: AssetChanges,
    ) -> AppResult<BatchUpdateResult> {
        self.require_library(library).await?;
        check_changes(&items, &changes)?;
        let result = self.inner.catalog.update_assets(library, &items, &changes).await?;
        if !result.updated.is_empty() {
            self.inner
                .catalog
                .append_audit(
                    "assets.update",
                    &library.to_string(),
                    json!({
                        "count": result.updated.len(),
                        "conflicts": result.conflicts.len(),
                        "rating": changes.rating,
                        "favorite": changes.favorite,
                        "flag": changes.flag.map(imgstow_domain::Flag::as_str),
                        "add_tags": changes.add_tags.len(),
                        "remove_tags": changes.remove_tags.len(),
                    }),
                )
                .await?;
            self.publish_assets(library, result.updated.iter().map(|v| v.id).collect());
        }
        Ok(result)
    }

    pub async fn list_tags(&self, library: LibraryId) -> AppResult<Vec<TagCount>> {
        self.require_library(library).await?;
        self.inner.catalog.list_tags(library).await
    }

    // ----- albums ------------------------------------------------------------

    pub async fn list_albums(&self, library: LibraryId) -> AppResult<Vec<Album>> {
        self.require_library(library).await?;
        self.inner.catalog.list_albums(library).await
    }

    async fn require_album(&self, id: AlbumId) -> AppResult<Album> {
        self.inner
            .catalog
            .get_album(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("album {id}")))
    }

    pub(crate) fn album_name(name: &str) -> AppResult<AlbumName> {
        AlbumName::new(name).map_err(|e| AppError::InvalidInput(e.to_string()))
    }

    /// Creates an album or album folder, at the top level or in a folder.
    pub async fn create_album(
        &self,
        library: LibraryId,
        parent: Option<AlbumId>,
        kind: AlbumKind,
        name: &str,
    ) -> AppResult<Album> {
        self.require_library(library).await?;
        let name = Self::album_name(name)?;
        let id = self.inner.catalog.insert_album(library, parent, kind, &name).await?;
        let album = self.require_album(id).await?;
        self.inner
            .catalog
            .append_audit("albums.create", &id.to_string(), json!({ "kind": kind.as_str() }))
            .await?;
        self.publish_albums(library);
        Ok(album)
    }

    /// Renames and/or moves an album based on the revision the client saw.
    pub async fn update_album(
        &self,
        id: AlbumId,
        revision: u64,
        name: Option<&str>,
        parent: Option<Option<AlbumId>>,
        cover: Option<Option<AssetId>>,
    ) -> AppResult<Album> {
        let album = self.require_album(id).await?;
        if name.is_none() && parent.is_none() && cover.is_none() {
            return Err(AppError::InvalidInput("nothing to change".into()));
        }
        let update = AlbumUpdate {
            revision,
            name: name.map(Self::album_name).transpose()?,
            parent,
            cover,
        };
        self.inner.catalog.update_album(id, &update).await?;
        self.inner
            .catalog
            .append_audit(
                "albums.update",
                &id.to_string(),
                json!({
                    "renamed": update.name.is_some(),
                    "moved": update.parent.is_some(),
                    "cover": update.cover.is_some(),
                }),
            )
            .await?;
        self.publish_albums(album.library_id);
        self.require_album(id).await
    }

    /// Deletes an album (its media stay in the library) or an empty folder.
    pub async fn delete_album(&self, id: AlbumId, revision: u64) -> AppResult<()> {
        let album = self.require_album(id).await?;
        self.inner.catalog.delete_album(id, revision).await?;
        self.inner
            .catalog
            .append_audit(
                "albums.delete",
                &id.to_string(),
                json!({ "kind": album.kind.as_str(), "count": album.count }),
            )
            .await?;
        self.publish_albums(album.library_id);
        Ok(())
    }

    /// Moves media of an album to a new place in its manual order, based on
    /// the album revision the client saw. Returns the album with its new revision.
    pub async fn reorder_album(&self, id: AlbumId, change: AlbumReorder) -> AppResult<Album> {
        let album = self.require_album(id).await?;
        if album.kind != AlbumKind::Album {
            return Err(AppError::InvalidInput("album folders have no order of media".into()));
        }
        if change.items.is_empty() || change.items.len() > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "a move applies to 1 to {MAX_BATCH_ITEMS} media at a time"
            )));
        }
        let mut seen = std::collections::HashSet::with_capacity(change.items.len());
        if !change.items.iter().all(|i| seen.insert(*i)) {
            return Err(AppError::InvalidInput("each medium may appear only once".into()));
        }
        let moved = self.inner.catalog.reorder_album_items(id, &change).await?;
        self.inner
            .catalog
            .append_audit("albums.reorder", &id.to_string(), json!({ "moved": moved }))
            .await?;
        self.publish_albums(album.library_id);
        self.require_album(id).await
    }

    /// Adds media to an album and removes others, in one transaction.
    pub async fn change_album_items(
        &self,
        id: AlbumId,
        add: Vec<AssetId>,
        remove: Vec<AssetId>,
    ) -> AppResult<AlbumItemsResult> {
        let album = self.require_album(id).await?;
        if album.kind != AlbumKind::Album {
            return Err(AppError::InvalidInput("album folders hold albums, not media".into()));
        }
        let total = add.len() + remove.len();
        if total == 0 || total > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "a change applies to 1 to {MAX_BATCH_ITEMS} media at a time"
            )));
        }
        let mut seen = std::collections::HashSet::with_capacity(total);
        if !add.iter().chain(&remove).all(|i| seen.insert(*i)) {
            return Err(AppError::InvalidInput("each medium may appear only once".into()));
        }
        let result = self
            .inner
            .catalog
            .change_album_items(album.library_id, id, &add, &remove)
            .await?;
        if result.added > 0 || result.removed > 0 {
            self.inner
                .catalog
                .append_audit(
                    "albums.items",
                    &id.to_string(),
                    json!({ "added": result.added, "removed": result.removed }),
                )
                .await?;
            self.publish_albums(album.library_id);
            // Media added to an album kept offline get their copies now (ADR 0050).
            if self.inner.catalog.pinned_albums(album.library_id).await?.contains(&id) {
                self.request_offline_sync(album.library_id);
            }
        }
        Ok(result)
    }

    pub(crate) async fn check_timeline_filter(
        &self,
        library: LibraryId,
        mut filter: TimelineFilter,
    ) -> AppResult<TimelineFilter> {
        self.require_library(library).await?;
        self.resolve_rule(library, &mut filter).await?;
        if filter
            .min_rating
            .is_some_and(|r| r == 0 || r > imgstow_domain::MAX_RATING)
        {
            return Err(AppError::InvalidInput("min_rating must be 1 to 5".into()));
        }
        if filter.order == TimelineOrder::Manual && filter.album.is_none() {
            return Err(AppError::InvalidInput("the manual order needs an album".into()));
        }
        if let Some(album) = filter.album {
            let album = self.require_album(album).await?;
            if album.library_id != library {
                return Err(AppError::NotFound(format!("album {} in this library", album.id)));
            }
            if album.kind != AlbumKind::Album {
                return Err(AppError::InvalidInput(
                    "album folders hold no media of their own".into(),
                ));
            }
        }
        if let Some(folder) = &mut filter.folder {
            let root = self.require_root(folder.root).await?;
            if root.library_id != library {
                return Err(AppError::NotFound(format!("folder {} in this library", folder.root)));
            }
            folder.path = normalize_folder_path(&folder.path)?;
        }
        Ok(filter)
    }

    /// The real folder structure of a storage root, as far as it contains media.
    /// Sorted depth-first, siblings by name.
    pub async fn folder_tree(&self, root_id: StorageRootId) -> AppResult<Vec<FolderNode>> {
        let root = self.require_root(root_id).await?;
        let counts = self.inner.catalog.folder_counts(root_id).await?;
        Ok(build_folder_tree(&root.display_name, &counts))
    }

    pub(crate) async fn require_root(&self, id: StorageRootId) -> AppResult<StorageRoot> {
        self.inner
            .catalog
            .get_storage_root(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("storage root {id}")))
    }

    pub async fn get_asset(&self, id: AssetId) -> AppResult<AssetDetail> {
        let mut detail = self
            .inner
            .catalog
            .get_asset(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("asset {id}")))?;
        if detail.summary.kind == imgstow_domain::MediaKind::Video {
            detail.video = Some(crate::video::video_info(
                detail.summary.format,
                detail.video_codec.as_deref(),
                detail.audio_codec.as_deref(),
                self.inner.renderer.video_decoders().as_ref(),
            ));
        }
        detail.offline = self.offline_state(id).await?;
        Ok(detail)
    }

    pub async fn media_tools(&self) -> Vec<ToolStatus> {
        self.inner.renderer.tools().await
    }
}

/// Validates a folder filter path: relative, `/`-separated, no `.`/`..`.
fn normalize_folder_path(path: &str) -> AppResult<String> {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    imgstow_domain::RelativeMediaPath::new(trimmed)
        .map(String::from)
        .map_err(|err| AppError::InvalidInput(format!("invalid folder path: {err}")))
}

/// Builds the folder list from per-folder file counts, adding folders that only
/// contain subfolders.
pub(crate) fn build_folder_tree(root_name: &str, counts: &[FolderCount]) -> Vec<FolderNode> {
    use std::collections::BTreeMap;
    // Key: path components, compared case-insensitively first so that siblings sort by name.
    let mut nodes: BTreeMap<Vec<(String, String)>, (u64, u64)> = BTreeMap::new();
    let key = |path: &str| -> Vec<(String, String)> {
        if path.is_empty() {
            Vec::new()
        } else {
            path.split('/').map(|c| (c.to_lowercase(), c.to_owned())).collect()
        }
    };
    nodes.entry(Vec::new()).or_default();
    for FolderCount { path, count } in counts {
        let k = key(path);
        for depth in 0..=k.len() {
            let entry = nodes.entry(k[..depth].to_vec()).or_default();
            entry.1 += count;
            if depth == k.len() {
                entry.0 += count;
            }
        }
    }
    nodes
        .into_iter()
        .map(|(k, (direct, total))| FolderNode {
            path: k.iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>().join("/"),
            name: k.last().map_or_else(|| root_name.to_owned(), |(_, c)| c.clone()),
            depth: u32::try_from(k.len()).unwrap_or(u32::MAX),
            media_count: direct,
            total_count: total,
        })
        .collect()
}

/// Most media one batch change may address (one transaction, a few ms per 100).
pub const MAX_BATCH_ITEMS: usize = 5000;
/// Most tags one batch change may add and remove together.
pub const MAX_BATCH_TAGS: usize = 50;

/// `YYYY-MM-DD` with digits only (the value is used as a key bound, not parsed
/// as a calendar date: a day without media simply starts at the next one).
fn is_capture_day(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Checks a batch change before anything is applied.
pub(crate) fn check_changes(items: &[AssetVersion], changes: &AssetChanges) -> AppResult<()> {
    if items.is_empty() || items.len() > MAX_BATCH_ITEMS {
        return Err(AppError::InvalidInput(format!(
            "a change applies to 1 to {MAX_BATCH_ITEMS} media at a time"
        )));
    }
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    if !items.iter().all(|i| seen.insert(i.id)) {
        return Err(AppError::InvalidInput("each medium may appear only once".into()));
    }
    if changes.is_empty() {
        return Err(AppError::InvalidInput("nothing to change".into()));
    }
    if changes.rating.is_some_and(|r| r > imgstow_domain::MAX_RATING) {
        return Err(AppError::InvalidInput("rating must be 0 to 5".into()));
    }
    if changes.add_tags.len() + changes.remove_tags.len() > MAX_BATCH_TAGS {
        return Err(AppError::InvalidInput(format!(
            "at most {MAX_BATCH_TAGS} tags per change"
        )));
    }
    let added: std::collections::HashSet<String> = changes.add_tags.iter().map(|t| t.key()).collect();
    if changes.remove_tags.iter().any(|t| added.contains(&t.key())) {
        return Err(AppError::InvalidInput(
            "a tag cannot be added and removed at once".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn capture_days_are_validated() {
        assert!(super::is_capture_day("2024-05-03"));
        for bad in ["2024-5-03", "2024-05-03T", "2024/05/03", "abcd-ef-gh", "", "2024-05-0x"] {
            assert!(!super::is_capture_day(bad), "{bad}");
        }
    }

    use super::*;

    #[test]
    fn folder_tree_adds_intermediate_folders_and_sums_counts() {
        let counts = vec![
            FolderCount {
                path: String::new(),
                count: 2,
            },
            FolderCount {
                path: "Noel/2024".into(),
                count: 3,
            },
            FolderCount {
                path: "noel b".into(),
                count: 1,
            },
            FolderCount {
                path: "Ferien".into(),
                count: 4,
            },
        ];
        let tree = build_folder_tree("Pictures", &counts);
        let view: Vec<(&str, &str, u32, u64, u64)> = tree
            .iter()
            .map(|n| (n.path.as_str(), n.name.as_str(), n.depth, n.media_count, n.total_count))
            .collect();
        assert_eq!(
            view,
            vec![
                ("", "Pictures", 0, 2, 10),
                ("Ferien", "Ferien", 1, 4, 4),
                ("Noel", "Noel", 1, 0, 3),
                ("Noel/2024", "2024", 2, 3, 3),
                ("noel b", "noel b", 1, 1, 1),
            ]
        );
    }

    #[test]
    fn folder_paths_are_validated() {
        assert_eq!(normalize_folder_path("/a/b/").unwrap(), "a/b");
        assert_eq!(normalize_folder_path("").unwrap(), "");
        assert!(normalize_folder_path("a/../b").is_err());
    }
}
