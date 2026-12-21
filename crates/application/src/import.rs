//! Managed folders and imports into them (LIB-01.2, IMP-01, CAT-05; ADR 0016).
//!
//! An import runs in two durable stages, each a job:
//! 1. **Plan** (dry run): walks and hashes the source, reads the capture time,
//!    and records for every file what will happen: copy to a target path
//!    (renamed when the name is taken), skip as a duplicate (same content in
//!    the library or earlier in the import), or not readable. Nothing is
//!    written to storage.
//! 2. **Copy**: works through the plan with a per-file journal
//!    `planned -> staged -> published -> committed`:
//!    * copy into the hidden staging area, keeping the modification time;
//!    * verify: the bytes read must match the planned checksum, and the staged
//!      file read back must match too;
//!    * publish at the target path without replacing anything;
//!    * write asset, location and the journal state in one transaction.
//!
//! The source is only ever read. A crash leaves each file in a recorded state;
//! [`App::recover_imports`] finishes or rolls back every file at the next start,
//! and the copy can be continued. Running an import again skips files whose
//! content is already in the library.

use crate::error::{AppError, AppResult};
use crate::model::*;
use crate::ports::RootMarker;
use crate::scan::{METADATA_VERSION, capture_time, prewarm_thumbnail};
use crate::service::App;
use imgstow_domain::{
    AccessMode, AssetId, Availability, ImportId, JobId, JobStatus, LibraryId, LocationId, RelativeMediaPath,
    StorageRootId,
};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// Planned items written per transaction.
const PLAN_BATCH: usize = 500;
/// Journal items read per query while copying.
const COPY_BATCH: u32 = 200;
/// Most files one import may hold (the plan is kept in memory while planning).
pub const MAX_IMPORT_FILES: u64 = 500_000;
/// Names tried for a taken target (`name (2).jpg` ... `name (999).jpg`).
const MAX_NAME_SUFFIX: u32 = 999;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);

/// What planning found out about one source file.
struct Probe {
    path: RelativeMediaPath,
    format: imgstow_domain::MediaFormat,
    size_bytes: u64,
    modified_at: Option<OffsetDateTime>,
    sidecar: Option<RelativeMediaPath>,
    result: Result<(String, String), String>,
}

/// Result of one journal step of a file while copying.
enum Copied {
    Committed(AssetId),
    Duplicate,
}

/// Space left free on a volume after writing (ADR 0027).
pub(crate) const FREE_SPACE_RESERVE: u64 = 256 * MB;
const MB: u64 = 1024 * 1024;

impl App {
    // ----- managed folders -------------------------------------------------------

    /// Registers a folder that imgstow manages: imports copy files into it. The
    /// folder must be empty or new, and must not overlap another storage root.
    pub async fn add_managed_folder(&self, library: LibraryId, location: &str) -> AppResult<StorageRoot> {
        self.require_library(library).await?;
        let storage = &self.inner.storage;
        let canonical = storage.managed_folder_candidate(location).await?;
        self.check_folder_policy(&canonical)?;
        self.check_no_overlap(library, &canonical).await?;
        let location = canonical
            .to_str()
            .ok_or_else(|| AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into()))?
            .to_owned();
        let id = StorageRootId::new();
        storage.prepare_managed_folder(&canonical, id).await?;
        let display_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&location)
            .to_owned();
        let root = StorageRoot {
            id,
            library_id: library,
            provider: ProviderKind::Filesystem,
            location,
            display_name,
            access_mode: AccessMode::ReadWrite,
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
                json!({ "library": library.to_string(), "provider": "filesystem", "access_mode": "read_write" }),
            )
            .await?;
        Ok(root)
    }

    /// Checks a managed root before writing into it (STO-01.2, ADR 0027): it is
    /// reachable, it is the registered folder (identity marker), it is writable
    /// and its volume has `needed` bytes plus a reserve free. A folder that is
    /// not the registered one is marked offline.
    pub(crate) async fn ensure_writable_root(&self, root: &StorageRoot, needed: u64) -> AppResult<()> {
        let storage = &self.inner.storage;
        let catalog = &self.inner.catalog;
        if let Err(err) = storage.check_available(root).await {
            let _ = catalog.set_root_availability(root.id, Availability::Offline).await;
            return Err(err);
        }
        let refuse = |reason: String| AppError::Unavailable(reason);
        match storage.root_marker(root).await? {
            RootMarker::Matches => {}
            RootMarker::Unmarked => {
                // Set up before markers existed; its work area shows it is the real folder.
                storage.write_root_marker(root).await?;
                catalog
                    .append_audit("storage_root.marker", &root.id.to_string(), json!({ "written": true }))
                    .await?;
            }
            RootMarker::Other(other) => {
                let _ = catalog.set_root_availability(root.id, Availability::Offline).await;
                return Err(refuse(format!(
                    "'{}' now holds another managed folder ({other}); is the right drive connected?",
                    root.display_name
                )));
            }
            RootMarker::Missing => {
                let _ = catalog.set_root_availability(root.id, Availability::Offline).await;
                return Err(refuse(format!(
                    "'{}' is not the managed folder that was set up (its work area is missing); is the drive connected?",
                    root.display_name
                )));
            }
        }
        if root.availability != Availability::Online {
            let _ = catalog.set_root_availability(root.id, Availability::Online).await;
        }
        if let Some(free) = storage.writable_space(root).await? {
            let wanted = needed.saturating_add(FREE_SPACE_RESERVE);
            if free < wanted {
                return Err(AppError::Conflict(format!(
                    "not enough free space in '{}': {} MB needed (including a reserve of {} MB), {} MB free",
                    root.display_name,
                    wanted.div_ceil(MB),
                    FREE_SPACE_RESERVE / MB,
                    free / MB
                )));
            }
        }
        Ok(())
    }

    // ----- imports -----------------------------------------------------------------

    pub async fn list_imports(&self, library: LibraryId) -> AppResult<Vec<Import>> {
        self.require_library(library).await?;
        self.inner.catalog.list_imports(library, 50).await
    }

    pub async fn get_import(&self, id: ImportId) -> AppResult<Import> {
        self.inner
            .catalog
            .get_import(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("import {id}")))
    }

    pub async fn import_items(
        &self,
        id: ImportId,
        action: Option<ImportAction>,
        after: Option<u64>,
        limit: u32,
    ) -> AppResult<Vec<ImportItem>> {
        self.get_import(id).await?;
        self.inner
            .catalog
            .list_import_items(id, action, after, limit.clamp(1, 500))
            .await
    }

    pub(crate) async fn managed_root(&self, library: LibraryId, id: StorageRootId) -> AppResult<StorageRoot> {
        let root = self
            .inner
            .catalog
            .get_storage_root(id)
            .await?
            .filter(|r| r.library_id == library)
            .ok_or_else(|| AppError::NotFound(format!("storage root {id}")))?;
        if root.access_mode != AccessMode::ReadWrite {
            return Err(AppError::InvalidInput(
                "imports go into a managed folder, not into a referenced folder".into(),
            ));
        }
        if let Err(err) = self.inner.storage.check_available(&root).await {
            let _ = self
                .inner
                .catalog
                .set_root_availability(root.id, Availability::Offline)
                .await;
            return Err(err);
        }
        Ok(root)
    }

    /// Starts an import: validates source and target and runs the plan (dry
    /// run). Nothing is copied before [`App::start_import`].
    pub async fn create_import(
        &self,
        library: LibraryId,
        source: &str,
        target: StorageRootId,
        layout: ImportLayout,
    ) -> AppResult<Import> {
        self.require_library(library).await?;
        let target = self.managed_root(library, target).await?;
        let source = self.inner.storage.resolve_folder(source).await?;
        self.check_folder_policy(&source)?;
        self.plan_import_with(library, &source, target, layout, true).await
    }

    /// Plans an import from a resolved source folder that passed the folder
    /// policy (or is imgstow's own upload folder).
    pub(crate) async fn plan_import_from(
        &self,
        library: LibraryId,
        source: &Path,
        target: StorageRoot,
        layout: ImportLayout,
    ) -> AppResult<Import> {
        self.plan_import_with(library, source, target, layout, false).await
    }

    /// Plans an import; with `takeout`, a Google Takeout export in the source
    /// is recognised and read with its JSON files (ADR 0051).
    async fn plan_import_with(
        &self,
        library: LibraryId,
        source: &Path,
        target: StorageRoot,
        layout: ImportLayout,
        takeout: bool,
    ) -> AppResult<Import> {
        let managed = Path::new(&target.location);
        if source.starts_with(managed) || managed.starts_with(source) {
            return Err(AppError::InvalidInput(
                "the source must not be inside the managed folder or contain it".into(),
            ));
        }
        let source = source
            .to_str()
            .ok_or_else(|| AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into()))?
            .to_owned();
        if let Some(active) = self.inner.catalog.active_job_for_root(target.id).await? {
            return Err(AppError::Conflict(format!(
                "the managed folder is busy (job {active}); try again when it has finished"
            )));
        }
        let id = ImportId::new();
        // An imgstow export first (ADR 0053), else Google Takeout (ADR 0051).
        let exported = if takeout {
            self.export_source(Path::new(&source)).await?
        } else {
            None
        };
        let found = match &exported {
            Some(export) => crate::takeout::TakeoutPlan {
                media_root: Some(export.media_root.clone()),
                ..Default::default()
            },
            None if takeout => self.takeout_source(id, Path::new(&source)).await?,
            None => crate::takeout::TakeoutPlan::default(),
        };
        let job = self.new_job(JobKind::ImportPlan, library, target.id).await?;
        let import = Import {
            id,
            library_id: library,
            target_root_id: target.id,
            source,
            source_kind: found.kind,
            takeout: (found.kind == ImportSourceKind::Takeout).then(|| crate::takeout::TakeoutSummary {
                archives: found.archives,
                ..Default::default()
            }),
            media_root: found.media_root,
            extract_dir: found.extract_dir,
            export: exported.as_ref().map(|e| crate::export_import::ImportedExport {
                library_name: e.library_name.clone(),
                trashed: 0,
            }),
            export_manifest: exported.map(|e| e.manifest_sha256),
            layout,
            status: ImportStatus::Planning,
            plan_job_id: Some(job.id),
            copy_job_id: None,
            message: None,
            created_at: OffsetDateTime::now_utc(),
            summary: ImportSummary::default(),
        };
        self.inner.catalog.insert_import(&import).await?;
        self.inner
            .catalog
            .append_audit(
                "import.plan",
                &import.id.to_string(),
                json!({
                    "library": library.to_string(),
                    "target": target.id.to_string(),
                    "layout": layout.as_str(),
                    "source_kind": import.source_kind.as_str(),
                }),
            )
            .await?;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let planned = import.clone();
        tokio::spawn(async move {
            app.run_plan(&planned, &target, job.id, cancel).await;
            app.unregister_job(job.id);
        });
        Ok(import)
    }

    /// Copies a planned import into its managed folder; also continues a
    /// cancelled or interrupted copy.
    pub async fn start_import(&self, id: ImportId) -> AppResult<Import> {
        let import = self.get_import(id).await?;
        if import.status != ImportStatus::Planned {
            return Err(AppError::Conflict(format!(
                "the import is {} and cannot be started",
                import.status.as_str()
            )));
        }
        let target = self.managed_root(import.library_id, import.target_root_id).await?;
        // The plan's own job is marked finished just after the import is
        // marked planned: it does not make the folder busy for its import.
        if let Some(active) = self.inner.catalog.active_job_for_root(target.id).await?
            && Some(active) != import.plan_job_id
        {
            return Err(AppError::Conflict(format!(
                "the managed folder is busy (job {active}); try again when it has finished"
            )));
        }
        // What is left to copy, estimated from the plan.
        let summary = &import.summary;
        let left = summary.to_copy.saturating_sub(summary.committed);
        let needed = if summary.to_copy == 0 {
            0
        } else {
            u64::try_from(u128::from(summary.copy_bytes) * u128::from(left) / u128::from(summary.to_copy))
                .unwrap_or(u64::MAX)
        };
        self.ensure_writable_root(&target, needed).await?;
        let job = self.new_job(JobKind::Import, import.library_id, target.id).await?;
        self.inner
            .catalog
            .set_import_status(id, ImportStatus::Copying, None, Some(job.id), None)
            .await?;
        self.inner
            .catalog
            .append_audit("import.start", &id.to_string(), json!({ "job": job.id.to_string() }))
            .await?;
        // Read before the copy starts: a short copy may finish before a later
        // read, and the caller is told what was started.
        let started = self.get_import(id).await?;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let source = self.source_root(&import);
        tokio::spawn(async move {
            app.run_copy(id, &source, &target, job.id, cancel).await;
            app.unregister_job(job.id);
        });
        Ok(started)
    }

    /// Discards a plan that is not copying. Files already copied stay in the
    /// library; the rest of the plan is dropped.
    pub async fn discard_import(&self, id: ImportId) -> AppResult<Import> {
        let import = self.get_import(id).await?;
        if !matches!(import.status, ImportStatus::Planned | ImportStatus::Failed) {
            return Err(AppError::Conflict(format!(
                "the import is {} and cannot be discarded",
                import.status.as_str()
            )));
        }
        self.inner
            .catalog
            .set_import_status(id, ImportStatus::Discarded, None, None, None)
            .await?;
        self.inner
            .catalog
            .append_audit("import.discard", &id.to_string(), json!({}))
            .await?;
        self.remove_extracted(&import).await;
        self.get_import(id).await
    }

    // ----- jobs ---------------------------------------------------------------------

    pub(crate) async fn new_job(&self, kind: JobKind, library: LibraryId, root: StorageRootId) -> AppResult<Job> {
        let job = Job {
            id: JobId::new(),
            kind,
            library_id: library,
            storage_root_id: Some(root),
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
        Ok(job)
    }

    pub(crate) fn register_job(&self, id: JobId) -> AppResult<CancellationToken> {
        let cancel = CancellationToken::new();
        self.inner
            .running
            .lock()
            .map_err(|_| AppError::internal("job registry poisoned"))?
            .insert(id, cancel.clone());
        Ok(cancel)
    }

    pub(crate) fn unregister_job(&self, id: JobId) {
        if let Ok(mut running) = self.inner.running.lock() {
            running.remove(&id);
        }
    }

    pub(crate) async fn finish(&self, job: JobId, status: JobStatus, progress: &JobProgress, message: Option<&str>) {
        let _ = self.inner.catalog.finish_job(job, status, progress, message).await;
        self.publish_job(job).await;
        // Imported photos are compared in the background (ADR 0039).
        self.request_similar_hashing();
    }

    /// The source folder as a transient read-only root (never stored).
    fn source_root(&self, import: &Import) -> StorageRoot {
        StorageRoot {
            id: StorageRootId::new(),
            library_id: import.library_id,
            provider: ProviderKind::Filesystem,
            location: import.media_root.clone().unwrap_or_else(|| import.source.clone()),
            display_name: Path::new(&import.source)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("source")
                .to_owned(),
            access_mode: AccessMode::ReadOnly,
            availability: Availability::Online,
            created_at: import.created_at,
            last_scan_at: None,
            scan_filter: imgstow_domain::ScanFilter::default(),
            auto_scan_minutes: None,
            connection: None,
        }
    }

    // ----- plan ---------------------------------------------------------------------

    async fn run_plan(&self, import: &Import, target: &StorageRoot, job: JobId, cancel: CancellationToken) {
        let mut progress = JobProgress::default();
        let outcome = self.plan(import, target, job, &cancel, &mut progress).await;
        let catalog = &self.inner.catalog;
        match outcome {
            Ok(()) if cancel.is_cancelled() => {
                let _ = catalog.clear_import_items(import.id).await;
                let message = "planning was cancelled; nothing was copied";
                let _ = catalog
                    .set_import_status(import.id, ImportStatus::Failed, None, None, Some(message))
                    .await;
                self.remove_extracted(import).await;
                self.finish(job, JobStatus::Cancelled, &progress, Some(message)).await;
            }
            Ok(()) => {
                let status = if progress.error_count > 0 {
                    JobStatus::CompletedWithErrors
                } else {
                    JobStatus::Succeeded
                };
                let _ = catalog
                    .set_import_status(import.id, ImportStatus::Planned, None, None, None)
                    .await;
                self.finish(job, status, &progress, None).await;
            }
            Err(err) => {
                let _ = catalog.clear_import_items(import.id).await;
                let message = format!("planning failed; nothing was copied ({err})");
                let _ = catalog
                    .set_import_status(import.id, ImportStatus::Failed, None, None, Some(&message))
                    .await;
                self.remove_extracted(import).await;
                self.finish(job, JobStatus::Failed, &progress, Some(&message)).await;
            }
        }
    }

    async fn plan(
        &self,
        import: &Import,
        target: &StorageRoot,
        job: JobId,
        cancel: &CancellationToken,
        progress: &mut JobProgress,
    ) -> AppResult<()> {
        let inner = &self.inner;
        let mut source = self.source_root(import);
        let takeout = if import.source_kind == ImportSourceKind::Takeout {
            inner
                .storage
                .check_available(&self.source_root(&Import {
                    media_root: None,
                    ..import.clone()
                }))
                .await?;
            let (root, index) = self.prepare_takeout(import, job).await?;
            source.location = root;
            Some(index)
        } else {
            None
        };
        inner.storage.check_available(&source).await?;
        let exported = match &import.export_manifest {
            Some(sha) => Some(self.export_expectations(import, sha).await?),
            None => None,
        };
        let mut trashed = 0u64;
        let mut sidecars: Vec<crate::takeout::TakeoutItem> = Vec::new();

        // 1. Walk the source; hash and read the capture time of each file
        //    (bounded concurrency). Probes are kept in walk order.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::ports::ScanEvent>(256);
        let walker = {
            let (storage, source, cancel) = (inner.storage.clone(), source.clone(), cancel.clone());
            tokio::spawn(async move { storage.scan(&source, tx, cancel).await })
        };
        let concurrency = inner.config.scan_concurrency.max(1);
        let mut tasks: JoinSet<(usize, Probe)> = JoinSet::new();
        let mut probes: Vec<Option<Probe>> = Vec::new();
        let mut events_open = true;
        let mut last_report = Instant::now();
        while events_open || !tasks.is_empty() {
            tokio::select! {
                () = cancel.cancelled() => {
                    tasks.abort_all();
                    break;
                }
                Some(joined) = tasks.join_next(), if !tasks.is_empty() => {
                    let (index, probe) = joined.map_err(AppError::internal)?;
                    progress.processed += 1;
                    probes[index] = Some(probe);
                }
                event = rx.recv(), if events_open && tasks.len() < concurrency => match event {
                    None => events_open = false,
                    Some(crate::ports::ScanEvent::File(file)) => {
                        let sidecar = takeout.as_ref().and_then(|t| t.files.get(file.path.as_str()));
                        // Media in the Google Photos trash are left out.
                        // So are media in the trash of an exported library.
                        if sidecar.is_some_and(|s| s.trashed)
                            || exported.as_ref().is_some_and(|e| e.trashed.contains(file.path.as_str()))
                        {
                            trashed += 1;
                            continue;
                        }
                        let taken_at = sidecar.and_then(|s| s.taken_at);
                        progress.discovered += 1;
                        if progress.discovered > MAX_IMPORT_FILES {
                            tasks.abort_all();
                            return Err(AppError::InvalidInput(format!(
                                "the source holds more than {MAX_IMPORT_FILES} media; import its folders one at a time"
                            )));
                        }
                        let index = probes.len();
                        probes.push(None);
                        let (app, source) = (self.clone(), source.clone());
                        tasks.spawn(async move { (index, app.probe(&source, file, taken_at).await) });
                    }
                    Some(crate::ports::ScanEvent::Problem { item, message }) => {
                        progress.error_count += 1;
                        let _ = inner.catalog.add_job_issue(job, IssueSeverity::Error, &item, &message).await;
                    }
                    Some(crate::ports::ScanEvent::Skipped { item, message }) => {
                        progress.warning_count += 1;
                        let _ = inner.catalog.add_job_issue(job, IssueSeverity::Warning, &item, &message).await;
                    }
                },
            }
            if last_report.elapsed() >= PROGRESS_INTERVAL {
                let _ = inner.catalog.update_job_progress(job, progress).await;
                self.publish_job(job).await;
                last_report = Instant::now();
            }
        }
        while tasks.join_next().await.is_some() {}
        drop(rx);
        if cancel.is_cancelled() {
            return Ok(());
        }
        walker
            .await
            .map_err(|e| AppError::Internal(format!("source walk failed: {e}")))??;

        // 2. Decide in walk order: duplicates, target names, collisions.
        let mut seen: HashMap<String, u64> = HashMap::new();
        let mut reserved: HashSet<String> = HashSet::new();
        let mut batch = Vec::with_capacity(PLAN_BATCH);
        let (mut to_copy, mut duplicates) = (0u64, 0u64);
        // Photos first, so that the video of a Live Photo can follow its
        // photo into the same folder under the same name (ADR 0052).
        let mut order: Vec<usize> = (0..probes.len()).collect();
        order.sort_by_key(|&i| {
            probes[i]
                .as_ref()
                .is_some_and(|p| p.format.kind() == imgstow_domain::MediaKind::Video)
        });
        let mut photo_targets: HashMap<String, RelativeMediaPath> = HashMap::new();
        for seq in order {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let Some(probe) = probes[seq].take() else { continue };
            let seq = seq as u64;
            if let Some(file) = takeout.as_ref().and_then(|t| t.files.get(probe.path.as_str())) {
                sidecars.push(crate::takeout::TakeoutItem {
                    seq,
                    sidecar: file.sidecar.clone(),
                    taken_at: file.taken_at,
                    gps: file.gps,
                    description: file.description.clone(),
                    favorite: file.favorite,
                    album: file.album.clone(),
                });
            }
            let mut item = NewImportItem {
                seq,
                id: uuid::Uuid::now_v7(),
                source_path: probe.path.clone(),
                format: probe.format,
                size_bytes: probe.size_bytes,
                modified_at: probe.modified_at,
                sha256: None,
                capture_local: None,
                action: ImportAction::Error,
                duplicate_of: None,
                target_path: None,
                renamed: false,
                message: None,
                sidecar: probe.sidecar.clone(),
            };
            match probe.result {
                Err(message) => {
                    progress.error_count += 1;
                    let _ = inner
                        .catalog
                        .add_job_issue(job, IssueSeverity::Error, probe.path.as_str(), &message)
                        .await;
                    item.message = Some(message);
                }
                Ok((sha, _))
                    if exported
                        .as_ref()
                        .is_some_and(|e| e.sha256.get(probe.path.as_str()) != Some(&sha)) =>
                {
                    // Not what the export's manifest lists: never imported.
                    let message = "not part of the export, or other content than its manifest lists".to_owned();
                    progress.error_count += 1;
                    let _ = inner
                        .catalog
                        .add_job_issue(job, IssueSeverity::Error, probe.path.as_str(), &message)
                        .await;
                    item.message = Some(message);
                }
                Ok((sha, capture_local)) => {
                    item.sha256 = Some(sha.clone());
                    item.capture_local = Some(capture_local.clone());
                    if let Some(asset) = inner.catalog.asset_with_content(import.library_id, &sha).await? {
                        item.action = ImportAction::Duplicate;
                        item.duplicate_of = Some(asset);
                        item.message = Some("already in the library".into());
                        duplicates += 1;
                    } else if let Some(first) = seen.get(&sha) {
                        item.action = ImportAction::Duplicate;
                        item.message = Some(format!("same content as item {first} of this import"));
                        duplicates += 1;
                    } else {
                        seen.insert(sha, seq);
                        let pair = live_pair_key(&probe.path);
                        let wanted = match photo_targets.get(&pair) {
                            Some(photo) if probe.format.kind() == imgstow_domain::MediaKind::Video => {
                                beside(photo, probe.path.file_name())?
                            }
                            _ => target_path(import.layout, &capture_local, probe.path.file_name())?,
                        };
                        let (path, renamed) = self.free_target(target, &wanted, &reserved, Some(import.id)).await?;
                        reserved.insert(path.collision_key());
                        if probe.format.kind() != imgstow_domain::MediaKind::Video {
                            photo_targets.entry(pair).or_insert_with(|| path.clone());
                        }
                        item.action = ImportAction::Copy;
                        item.target_path = Some(path);
                        item.renamed = renamed;
                        to_copy += 1;
                    }
                }
            }
            batch.push(item);
            if batch.len() >= PLAN_BATCH {
                inner.catalog.insert_import_items(import.id, &batch).await?;
                inner.catalog.insert_import_takeout(import.id, &sidecars).await?;
                batch.clear();
                sidecars.clear();
            }
        }
        inner.catalog.insert_import_items(import.id, &batch).await?;
        inner.catalog.insert_import_takeout(import.id, &sidecars).await?;
        if trashed > 0 {
            inner.catalog.set_import_trashed(import.id, trashed).await?;
        }
        progress.added = to_copy;
        progress.unchanged = duplicates;
        let _ = inner.catalog.update_job_progress(job, progress).await;
        Ok(())
    }

    async fn probe(&self, source: &StorageRoot, file: crate::ports::DiscoveredFile, taken_at: Option<i64>) -> Probe {
        let result = async {
            let sha = self.inner.storage.sha256(source, &file.path).await?;
            let local = self.inner.storage.local_file(source, &file.path).await?;
            let mut metadata = self.inner.metadata.read(&local, file.format).await.unwrap_or_default();
            if let Some(sidecar) = &file.sidecar
                && let Ok(bytes) = self
                    .inner
                    .storage
                    .read_sidecar(source, &sidecar.path, crate::ports::MAX_SIDECAR_BYTES)
                    .await
                && let Ok(values) = self.inner.metadata.parse_sidecar(&bytes)
            {
                crate::scan::apply_sidecar(&mut metadata, values);
            }
            let capture =
                takeout_capture(&metadata, taken_at).unwrap_or_else(|| capture_time(&metadata, file.modified_at));
            Ok::<_, AppError>((sha, capture.local_string()))
        }
        .await
        .map_err(|e| e.to_string());
        Probe {
            path: file.path,
            format: file.format,
            size_bytes: file.size_bytes,
            modified_at: file.modified_at,
            sidecar: file.sidecar.map(|s| s.path),
            result,
        }
    }

    /// The wanted path, or the first free variant `name (2).ext`, ... A path is
    /// taken when the catalog knows it (any letter case), another unfinished
    /// import reserved it, this plan reserved it, or a file exists there.
    pub(crate) async fn free_target(
        &self,
        target: &StorageRoot,
        wanted: &RelativeMediaPath,
        reserved: &HashSet<String>,
        import: Option<ImportId>,
    ) -> AppResult<(RelativeMediaPath, bool)> {
        for n in 1..=MAX_NAME_SUFFIX {
            let candidate = if n == 1 { wanted.clone() } else { numbered(wanted, n)? };
            let taken = reserved.contains(&candidate.collision_key())
                || self.inner.catalog.target_taken(target.id, &candidate, import).await?
                || self.inner.storage.exists(target, &candidate).await?;
            if !taken {
                return Ok((candidate, n > 1));
            }
        }
        Err(AppError::Conflict(format!(
            "no free name for '{}' in the managed folder",
            wanted.as_str()
        )))
    }

    // ----- copy ---------------------------------------------------------------------

    async fn run_copy(
        &self,
        id: ImportId,
        source: &StorageRoot,
        target: &StorageRoot,
        job: JobId,
        cancel: CancellationToken,
    ) {
        let inner = &self.inner;
        let mut progress = JobProgress::default();
        let summary = inner.catalog.import_summary(id).await.unwrap_or_default();
        progress.discovered = summary.to_copy;
        progress.unchanged = summary.duplicates;
        progress.added = summary.committed;
        progress.processed = summary.committed;

        let result = self.copy_all(id, source, target, job, &cancel, &mut progress).await;
        let library = target.library_id;
        // Live Photo pairs follow the copied files (ADR 0045), before the
        // import says it has finished.
        if let Err(err) = inner.catalog.pair_live_photos(library).await {
            tracing::warn!(%err, "Live Photo pairs could not be updated");
        }
        let (import_status, job_status, message) = match result {
            Err(err) => (
                ImportStatus::Planned,
                JobStatus::Failed,
                Some(format!(
                    "copy stopped; already copied media are kept and the import can be continued ({err})"
                )),
            ),
            Ok(()) if cancel.is_cancelled() => (
                ImportStatus::Planned,
                JobStatus::Cancelled,
                Some("cancelled; already copied media are kept and the import can be continued".to_owned()),
            ),
            Ok(()) if progress.error_count > 0 => (ImportStatus::Finished, JobStatus::CompletedWithErrors, None),
            Ok(()) => (ImportStatus::Finished, JobStatus::Succeeded, None),
        };
        let import = inner.catalog.get_import(id).await.ok().flatten();
        let takeout = import.as_ref().filter(|i| i.source_kind == ImportSourceKind::Takeout);
        let (job_status, message) = match takeout {
            Some(_) if import_status == ImportStatus::Finished => match self.apply_takeout(id, library).await {
                Ok(()) => (job_status, message),
                Err(err) => (
                    JobStatus::CompletedWithErrors,
                    Some(format!(
                        "the media were copied, but favourites and albums could not all be set ({err})"
                    )),
                ),
            },
            _ => (job_status, message),
        };
        // An imgstow export: its organisation follows in its own job (ADR 0053).
        let (job_status, message) = match import.as_ref() {
            Some(import) if import_status == ImportStatus::Finished => match &import.export_manifest {
                Some(sha) => match self.apply_imported_export(import, sha).await {
                    Ok(()) => (job_status, message),
                    Err(err) => (
                        JobStatus::CompletedWithErrors,
                        Some(format!(
                            "the media were copied, but the export's organisation could not be applied ({err}); apply the export from the settings"
                        )),
                    ),
                },
                None => (job_status, message),
            },
            _ => (job_status, message),
        };
        let _ = inner
            .catalog
            .set_import_status(id, import_status, None, None, message.as_deref())
            .await;
        let _ = inner
            .catalog
            .set_root_scanned(target.id, OffsetDateTime::now_utc())
            .await;
        // The extraction is removed before the job reports its end, so whoever
        // waits for the job finds it gone.
        if let Some(import) = takeout
            && import_status == ImportStatus::Finished
        {
            self.remove_extracted(import).await;
        }
        self.finish(job, job_status, &progress, message.as_deref()).await;
        let _ = inner
            .catalog
            .append_audit(
                "import.finish",
                &id.to_string(),
                json!({
                    "job": job.to_string(),
                    "status": job_status.as_str(),
                    "copied": progress.added,
                    "duplicates": progress.unchanged,
                    "errors": progress.error_count,
                }),
            )
            .await;
        self.publish_albums(library);
    }

    async fn copy_all(
        &self,
        id: ImportId,
        source: &StorageRoot,
        target: &StorageRoot,
        job: JobId,
        cancel: &CancellationToken,
        progress: &mut JobProgress,
    ) -> AppResult<()> {
        let inner = &self.inner;
        inner.storage.check_available(source).await?;
        let mut after = None;
        let mut last_report = Instant::now();
        let mut added = Vec::new();
        loop {
            let items = inner.catalog.pending_import_items(id, after, COPY_BATCH).await?;
            let Some(last) = items.last() else { break };
            after = Some(last.seq);
            for item in items {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                match self.copy_item(id, source, target, job, &item).await {
                    Ok(Copied::Committed(asset)) => {
                        progress.added += 1;
                        progress.processed += 1;
                        added.push(asset);
                        prewarm_thumbnail(self, asset);
                    }
                    Ok(Copied::Duplicate) => {
                        progress.unchanged += 1;
                        progress.discovered = progress.discovered.saturating_sub(1);
                    }
                    Err(err @ AppError::Unavailable(_)) => {
                        // The managed folder or the source went away: stop,
                        // the import can be continued later.
                        let _ = inner
                            .catalog
                            .set_root_availability(target.id, Availability::Offline)
                            .await;
                        return Err(err);
                    }
                    Err(err) => {
                        progress.error_count += 1;
                        progress.processed += 1;
                        let message = err.to_string();
                        let _ = inner
                            .catalog
                            .set_import_item_state(id, item.seq, ImportItemState::Failed, Some(&message))
                            .await;
                        let _ = inner
                            .catalog
                            .add_job_issue(job, IssueSeverity::Error, item.source_path.as_str(), &message)
                            .await;
                    }
                }
                if last_report.elapsed() >= PROGRESS_INTERVAL {
                    let _ = inner.catalog.update_job_progress(job, progress).await;
                    self.publish_job(job).await;
                    self.publish_assets(target.library_id, std::mem::take(&mut added));
                    last_report = Instant::now();
                }
            }
        }
        self.publish_assets(target.library_id, added);
        Ok(())
    }

    /// Moves one file through the journal, starting from its recorded state.
    async fn copy_item(
        &self,
        id: ImportId,
        source: &StorageRoot,
        target: &StorageRoot,
        job: JobId,
        item: &JournalItem,
    ) -> AppResult<Copied> {
        let inner = &self.inner;
        let storage = &inner.storage;
        let staging = item.id.to_string();
        let mut item = item.clone();

        if item.state == ImportItemState::Staged {
            // A verified copy waits in staging; check it again (it may be gone).
            match storage.staged_sha256(target, &staging).await? {
                Some(sha) if sha == item.sha256 => {}
                _ => {
                    storage.discard_staged(target, &staging).await?;
                    inner
                        .catalog
                        .set_import_item_state(id, item.seq, ImportItemState::Planned, None)
                        .await?;
                    item.state = ImportItemState::Planned;
                }
            }
        }

        if item.state == ImportItemState::Planned {
            // Content imported meanwhile (another import, a rescan): skip.
            if let Some(asset) = inner
                .catalog
                .asset_with_content(target.library_id, &item.sha256)
                .await?
            {
                inner.catalog.skip_import_item(id, item.seq, asset).await?;
                return Ok(Copied::Duplicate);
            }
            // A leftover partial copy from a crash during the copy.
            storage.discard_staged(target, &staging).await?;
            let read = storage.stage_copy(source, &item.source_path, target, &staging).await?;
            if read != item.sha256 {
                storage.discard_staged(target, &staging).await?;
                return Err(AppError::Conflict(
                    "the file changed after the preview; plan the import again to include it".into(),
                ));
            }
            if storage.staged_sha256(target, &staging).await?.as_deref() != Some(item.sha256.as_str()) {
                storage.discard_staged(target, &staging).await?;
                return Err(AppError::Internal(
                    "the copy could not be verified; nothing was kept".into(),
                ));
            }
            inner
                .catalog
                .set_import_item_state(id, item.seq, ImportItemState::Staged, None)
                .await?;
            item.state = ImportItemState::Staged;
        }

        if item.state == ImportItemState::Staged {
            let mut attempts = 0;
            loop {
                match storage.publish_staged(target, &staging, &item.target_path).await {
                    Ok(()) => break,
                    Err(AppError::Conflict(_)) if attempts < 3 => {
                        // The name was taken after planning: use the next free one.
                        attempts += 1;
                        let (path, _) = self
                            .free_target(target, &item.target_path, &HashSet::new(), Some(id))
                            .await?;
                        inner.catalog.retarget_import_item(id, item.seq, &path).await?;
                        item.target_path = path;
                    }
                    Err(err) => return Err(err),
                }
            }
            inner
                .catalog
                .set_import_item_state(id, item.seq, ImportItemState::Published, None)
                .await?;
            item.state = ImportItemState::Published;
        }

        // Published: the file is at its target; write the catalog entry.
        // The source's time, not the upload time object storage sets.
        let source_modified = storage
            .stat(source, &item.source_path)
            .await
            .ok()
            .and_then(|(_, modified)| modified);
        self.commit_published(id, source, target, job, &item, source_modified)
            .await
            .map(Copied::Committed)
    }

    async fn commit_published(
        &self,
        id: ImportId,
        source: &StorageRoot,
        target: &StorageRoot,
        job: JobId,
        item: &JournalItem,
        source_modified: Option<OffsetDateTime>,
    ) -> AppResult<AssetId> {
        let inner = &self.inner;
        // A scan of the managed folder may have cataloged the file already.
        if let Some(known) = inner.catalog.find_location(target.id, &item.target_path).await? {
            if known.content_sha256 != item.sha256 {
                return Err(AppError::Conflict(format!(
                    "'{}' in the managed folder has other content than the imported file",
                    item.target_path.as_str()
                )));
            }
            inner
                .catalog
                .set_import_item_state(id, item.seq, ImportItemState::Committed, None)
                .await?;
            return Ok(known.asset_id);
        }
        let (size_bytes, modified_at) = inner.storage.stat(target, &item.target_path).await?;
        let local = inner.storage.local_file(target, &item.target_path).await?;
        let mut metadata = match inner.metadata.read(&local, item.format).await {
            Ok(m) => m,
            Err(err) => ExtractedMetadata {
                warnings: vec![format!("metadata could not be read: {err}")],
                ..ExtractedMetadata::default()
            },
        };
        for warning in metadata.warnings.drain(..) {
            let _ = inner
                .catalog
                .add_job_issue(job, IssueSeverity::Warning, item.source_path.as_str(), &warning)
                .await;
        }
        // The XMP sidecar comes along and is read like in a scan (ADR 0052).
        let mut sidecar_file = None;
        if let Some(sidecar) = &item.sidecar {
            match self.take_sidecar_along(source, sidecar, target, item).await {
                Ok((values, written)) => {
                    crate::scan::apply_sidecar(&mut metadata, values);
                    sidecar_file = Some(written);
                }
                Err(err) => {
                    let _ = inner
                        .catalog
                        .add_job_issue(
                            job,
                            IssueSeverity::Warning,
                            item.source_path.as_str(),
                            &format!("the XMP sidecar was not taken along: {err}"),
                        )
                        .await;
                }
            }
        }
        // A Google Takeout sidecar fills what the file does not say (ADR 0051).
        let sidecar = inner.catalog.import_takeout_item(id, item.seq).await?;
        if let Some(sidecar) = &sidecar {
            if metadata.gps.is_none() {
                metadata.gps = sidecar.gps;
            }
            if metadata.descriptive.description.is_none() {
                metadata.descriptive.description.clone_from(&sidecar.description);
            }
        }
        // Without a time in the metadata: the file's time where it came from
        // (a copy into a folder keeps it; object storage sets its own).
        let capture = takeout_capture(&metadata, sidecar.and_then(|s| s.taken_at))
            .unwrap_or_else(|| capture_time(&metadata, source_modified.or(modified_at)));
        let asset = NewAsset {
            id: AssetId::new(),
            library_id: target.library_id,
            kind: item.format.kind(),
            format: item.format,
            metadata,
            capture_time: capture,
        };
        let location = NewLocation {
            id: LocationId::new(),
            asset_id: asset.id,
            storage_root_id: target.id,
            relative_path: item.target_path.clone(),
            size_bytes,
            modified_at,
            content_sha256: item.sha256.clone(),
            metadata_version: METADATA_VERSION,
            sidecar: sidecar_file,
        };
        inner
            .catalog
            .commit_import_item(id, item.seq, &asset, &location, job)
            .await?;
        Ok(asset.id)
    }

    /// Copies the XMP sidecar of a source file next to the imported file, as
    /// `<name>.xmp` (it cannot belong to another file there), and returns
    /// what it says. Another program's content stays as it is (ADR 0038).
    async fn take_sidecar_along(
        &self,
        source: &StorageRoot,
        sidecar: &RelativeMediaPath,
        target: &StorageRoot,
        item: &JournalItem,
    ) -> AppResult<(DescriptiveMetadata, SidecarFile)> {
        let storage = &self.inner.storage;
        let bytes = storage
            .read_sidecar(source, sidecar, crate::ports::MAX_SIDECAR_BYTES)
            .await?;
        let values = self.inner.metadata.parse_sidecar(&bytes)?;
        let path = RelativeMediaPath::new(format!("{}.xmp", item.target_path.as_str()))
            .map_err(|e| AppError::InvalidInput(e.to_string()))?;
        if storage.exists(target, &path).await? {
            // Written before a stop, or an older file of that name: kept.
            let existing = storage
                .read_sidecar(target, &path, crate::ports::MAX_SIDECAR_BYTES)
                .await?;
            if existing != bytes {
                return Err(AppError::Conflict(format!(
                    "'{}' exists already and was left as it is",
                    path.as_str()
                )));
            }
        }
        let written = storage.write_sidecar(target, &path, bytes).await?;
        Ok((values, written))
    }

    // ----- recovery -----------------------------------------------------------------

    /// After a restart: a plan that was running is dropped (it wrote nothing);
    /// a copy that was running is brought to a consistent state file by file
    /// (staged copies are removed, published files are verified and entered in
    /// the catalog) and can be continued.
    pub async fn recover_imports(&self) -> AppResult<u64> {
        let catalog = &self.inner.catalog;
        let mut recovered = 0;
        for import in catalog.imports_with_status(&[ImportStatus::Planning]).await? {
            catalog.clear_import_items(import.id).await?;
            catalog
                .set_import_status(
                    import.id,
                    ImportStatus::Failed,
                    None,
                    None,
                    Some("planning was interrupted; nothing was copied. Discard it and plan again."),
                )
                .await?;
            self.remove_extracted(&import).await;
            recovered += 1;
        }
        for import in catalog.imports_with_status(&[ImportStatus::Copying]).await? {
            let message = match self.recover_copy(&import).await {
                Ok(n) => format!("the copy was interrupted ({n} files checked); continue to finish it"),
                Err(err) => format!("the copy was interrupted and could not be checked yet ({err}); continue to retry"),
            };
            catalog
                .set_import_status(import.id, ImportStatus::Planned, None, None, Some(&message))
                .await?;
            catalog
                .append_audit("import.recover", &import.id.to_string(), json!({ "message": message }))
                .await?;
            recovered += 1;
        }
        Ok(recovered)
    }

    async fn recover_copy(&self, import: &Import) -> AppResult<u64> {
        let inner = &self.inner;
        let target = inner
            .catalog
            .get_storage_root(import.target_root_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("storage root {}", import.target_root_id)))?;
        inner.storage.check_available(&target).await?;
        let job = import
            .copy_job_id
            .ok_or_else(|| AppError::internal("a copying import without its job"))?;
        let mut checked = 0;
        let mut after = None;
        loop {
            let items = inner.catalog.pending_import_items(import.id, after, COPY_BATCH).await?;
            let Some(last) = items.last() else { break };
            after = Some(last.seq);
            for item in items {
                let staging = item.id.to_string();
                match item.state {
                    ImportItemState::Planned => {
                        // A copy may have been cut off; drop it.
                        inner.storage.discard_staged(&target, &staging).await?;
                    }
                    ImportItemState::Staged => {
                        inner.storage.discard_staged(&target, &staging).await?;
                        inner
                            .catalog
                            .set_import_item_state(import.id, item.seq, ImportItemState::Planned, None)
                            .await?;
                        checked += 1;
                    }
                    ImportItemState::Published => {
                        let verified = inner.storage.sha256(&target, &item.target_path).await;
                        match verified {
                            Ok(sha) if sha == item.sha256 => {
                                let source = self.source_root(import);
                                self.commit_published(import.id, &source, &target, job, &item, None)
                                    .await?;
                            }
                            _ => {
                                // Not where the journal says, or other content: never
                                // touch it; the file is copied again under a free name.
                                inner
                                    .catalog
                                    .set_import_item_state(
                                        import.id,
                                        item.seq,
                                        ImportItemState::Planned,
                                        Some("the copy was not found after a restart and is made again"),
                                    )
                                    .await?;
                                let (path, _) = self
                                    .free_target(&target, &item.target_path, &HashSet::new(), Some(import.id))
                                    .await?;
                                inner.catalog.retarget_import_item(import.id, item.seq, &path).await?;
                            }
                        }
                        checked += 1;
                    }
                    _ => {}
                }
            }
        }
        Ok(checked)
    }
}

/// Target path of a file: layout folder plus the original file name.
fn target_path(layout: ImportLayout, capture_local: &str, name: &str) -> AppResult<RelativeMediaPath> {
    let folder = layout.folder(capture_local);
    let path = if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    };
    RelativeMediaPath::new(path).map_err(|e| AppError::InvalidInput(e.to_string()))
}

/// `2024/03/IMG_1.jpg` with `n = 2` becomes `2024/03/IMG_1 (2).jpg`.
fn numbered(path: &RelativeMediaPath, n: u32) -> AppResult<RelativeMediaPath> {
    let name = path.file_name();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    };
    let renamed = match ext {
        Some(ext) => format!("{stem} ({n}).{ext}"),
        None => format!("{stem} ({n})"),
    };
    let parent = path.parent();
    let full = if parent.is_empty() {
        renamed
    } else {
        format!("{parent}/{renamed}")
    };
    RelativeMediaPath::new(full).map_err(|e| AppError::InvalidInput(e.to_string()))
}

/// Folder and stem of a file, ignoring letter case: the photo and the video of
/// a Live Photo share it.
fn live_pair_key(path: &RelativeMediaPath) -> String {
    let name = path.file_name();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    format!("{}/{}", path.parent(), stem).to_lowercase()
}

/// `name`'s extension on the stem of `photo`, in `photo`'s folder.
fn beside(photo: &RelativeMediaPath, name: &str) -> AppResult<RelativeMediaPath> {
    let stem = photo.file_name().rsplit_once('.').map_or(photo.file_name(), |(s, _)| s);
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    let file = if ext.is_empty() {
        stem.to_owned()
    } else {
        format!("{stem}.{ext}")
    };
    let path = if photo.parent().is_empty() {
        file
    } else {
        format!("{}/{file}", photo.parent())
    };
    RelativeMediaPath::new(path).map_err(|e| AppError::InvalidInput(e.to_string()))
}

/// The capture time of a Takeout sidecar when the file has none of its own:
/// the instant shown in the system's time zone, like a file time.
fn takeout_capture(metadata: &ExtractedMetadata, taken_at: Option<i64>) -> Option<imgstow_domain::CaptureTime> {
    if metadata.capture_time.is_some() {
        return None;
    }
    let at = OffsetDateTime::from_unix_timestamp(taken_at?).ok()?;
    Some(imgstow_domain::CaptureTime::from_instant(
        crate::localtime::to_local(at),
        imgstow_domain::CaptureTimeSource::Takeout,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_follow_the_layout() {
        let at = "2024-03-17T10:20:30";
        let path = |layout| target_path(layout, at, "IMG_1.jpg").unwrap().as_str().to_owned();
        assert_eq!(path(ImportLayout::YearMonth), "2024/03/IMG_1.jpg");
        assert_eq!(path(ImportLayout::YearMonthDay), "2024/03/17/IMG_1.jpg");
        assert_eq!(path(ImportLayout::Year), "2024/IMG_1.jpg");
        assert_eq!(path(ImportLayout::Flat), "IMG_1.jpg");
    }

    #[test]
    fn taken_names_get_a_number_before_the_extension() {
        let p = RelativeMediaPath::new("2024/03/IMG_1.jpg").unwrap();
        assert_eq!(numbered(&p, 2).unwrap().as_str(), "2024/03/IMG_1 (2).jpg");
        let p = RelativeMediaPath::new("noext").unwrap();
        assert_eq!(numbered(&p, 3).unwrap().as_str(), "noext (3)");
        let p = RelativeMediaPath::new(".hidden.jpg").unwrap();
        assert_eq!(numbered(&p, 2).unwrap().as_str(), ".hidden (2).jpg");
    }
}
