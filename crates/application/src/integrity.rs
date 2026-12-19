//! Integrity check and report (OPS-01.3, ADR 0029).
//!
//! The check compares the catalog with the folders and the database with
//! itself. It only reads: files and the catalog stay as they are, and every
//! finding carries a suggestion the user can follow (rescan, reconnect,
//! restore). Unknown files are reported, never deleted.

use std::time::Instant;

use imgstow_domain::{AccessMode, Availability, JobId, JobStatus, LibraryId, Presence};
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

use crate::model::{FindingKind, IntegrityFinding, IntegrityReport, Job, JobKind, JobProgress, StorageRoot};
use crate::ports::{RootMarker, ScanEvent};
use crate::service::App;
use crate::{AppError, AppResult};

/// Cataloged files read per catalog query.
const PAGE: u32 = 500;
/// Findings written per batch.
const BATCH: usize = 200;
/// Findings kept per check; beyond it only the counts in the job message grow.
const MAX_FINDINGS: u64 = 20_000;

impl App {
    /// Starts an integrity check of a library. With `verify_content` every
    /// present file is read and its SHA-256 compared with the catalog (slow).
    pub async fn start_integrity_check(&self, library: LibraryId, verify_content: bool) -> AppResult<Job> {
        self.require_library(library).await?;
        let running = self.inner.catalog.list_jobs(library, 50).await?;
        if let Some(active) = running
            .iter()
            .find(|j| j.kind == JobKind::Integrity && !j.status.is_terminal())
        {
            return Err(AppError::Conflict(format!(
                "an integrity check of this library is already running (job {})",
                active.id
            )));
        }
        let job = Job {
            id: JobId::new(),
            kind: JobKind::Integrity,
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
        let app = self.clone();
        tokio::spawn(async move {
            let mut check = Check {
                app: app.clone(),
                job: job.id,
                library,
                cancel,
                verify_content,
                progress: JobProgress::default(),
                pending: Vec::new(),
                stored: 0,
                last_report: Instant::now(),
            };
            let result = check.run().await;
            let _ = check.flush().await;
            let (status, message) = match result {
                Ok(()) if check.cancel.is_cancelled() => (JobStatus::Cancelled, None),
                Ok(()) => (
                    if check.stored == 0 {
                        JobStatus::Succeeded
                    } else {
                        JobStatus::CompletedWithErrors
                    },
                    Some(summary(check.stored)),
                ),
                Err(err) => (JobStatus::Failed, Some(format!("integrity check failed: {err}"))),
            };
            let _ = app
                .inner
                .catalog
                .finish_job(job.id, status, &check.progress, message.as_deref())
                .await;
            app.unregister_job(job.id);
            app.publish_job(job.id).await;
        });
        Ok(job)
    }

    /// Findings of an integrity check: counts per kind and up to `limit`
    /// findings (of one kind, if given).
    pub async fn integrity_report(
        &self,
        job: JobId,
        kind: Option<FindingKind>,
        limit: u32,
    ) -> AppResult<IntegrityReport> {
        let found = self
            .inner
            .catalog
            .get_job(job)
            .await?
            .filter(|j| j.kind == JobKind::Integrity)
            .ok_or_else(|| AppError::NotFound(format!("integrity check {job}")))?;
        let _ = found;
        Ok(IntegrityReport {
            counts: self.inner.catalog.finding_counts(job).await?,
            findings: self.inner.catalog.findings(job, kind, limit.clamp(1, 1000)).await?,
        })
    }
}

fn summary(findings: u64) -> String {
    if findings == 0 {
        "no problems found".into()
    } else {
        format!("{findings} findings; nothing was changed")
    }
}

struct Check {
    app: App,
    job: JobId,
    library: LibraryId,
    cancel: CancellationToken,
    verify_content: bool,
    progress: JobProgress,
    pending: Vec<IntegrityFinding>,
    stored: u64,
    last_report: Instant,
}

impl Check {
    async fn run(&mut self) -> AppResult<()> {
        let catalog = self.app.inner.catalog.clone();
        let lines = catalog.quick_check().await?;
        if lines != ["ok"] {
            for line in lines.into_iter().take(100) {
                self.found(IntegrityFinding {
                    kind: FindingKind::Catalog,
                    storage_root_id: None,
                    relative_path: None,
                    asset_id: None,
                    detail: line,
                    suggestion: "Restore the catalog from a backup; until then, do not run scans or imports.".into(),
                })
                .await?;
            }
        }
        for root in catalog.list_storage_roots(self.library).await? {
            if self.cancel.is_cancelled() {
                return Ok(());
            }
            self.check_root(&root).await?;
        }
        Ok(())
    }

    async fn check_root(&mut self, root: &StorageRoot) -> AppResult<()> {
        let inner = self.app.inner.clone();
        if let Err(err) = inner.storage.check_available(root).await {
            let _ = inner
                .catalog
                .set_root_availability(root.id, Availability::Offline)
                .await;
            return self
                .found(IntegrityFinding {
                    kind: FindingKind::Offline,
                    storage_root_id: Some(root.id),
                    relative_path: None,
                    asset_id: None,
                    detail: format!(
                        "'{}' cannot be reached ({err}); its files were not checked",
                        root.display_name
                    ),
                    suggestion: "Connect the drive or share and check again.".into(),
                })
                .await;
        }
        if root.access_mode == AccessMode::ReadWrite {
            let marker = inner.storage.root_marker(root).await?;
            // Unmarked: set up before markers existed, its work area shows it is
            // the real folder (as for imports, ADR 0027).
            if matches!(marker, RootMarker::Other(_) | RootMarker::Missing) {
                // Another folder is mounted here: comparing its files with this
                // folder's catalog would report everything as missing.
                return self
                    .found(IntegrityFinding {
                        kind: FindingKind::ForeignFolder,
                        storage_root_id: Some(root.id),
                        relative_path: None,
                        asset_id: None,
                        detail: format!(
                            "'{}' does not carry this managed folder's identity; its files were not checked",
                            root.display_name
                        ),
                        suggestion: "Check that the right drive is connected at this location.".into(),
                    })
                    .await;
            }
        }
        self.check_cataloged(root).await?;
        self.check_unlisted(root).await
    }

    /// Every cataloged file: there, unchanged, and (on request) same content.
    async fn check_cataloged(&mut self, root: &StorageRoot) -> AppResult<()> {
        let inner = self.app.inner.clone();
        let mut after: Option<String> = None;
        loop {
            let files = inner.catalog.root_files(root.id, after.as_deref(), PAGE).await?;
            let Some(last) = files.last() else { break };
            after = Some(last.relative_path.as_str().to_owned());
            for file in files {
                if self.cancel.is_cancelled() {
                    return Ok(());
                }
                self.progress.discovered += 1;
                self.progress.processed += 1;
                let path = file.relative_path.as_str().to_owned();
                let stat = if file.presence == Presence::Present {
                    inner.storage.stat_file(root, &file.relative_path).await?
                } else {
                    None
                };
                let finding = match stat {
                    None => {
                        self.progress.missing += 1;
                        let elsewhere = inner
                            .catalog
                            .other_copy(self.library, &file.content_sha256, file.location_id)
                            .await?;
                        Some((
                            FindingKind::Missing,
                            format!("'{path}' is not in '{}'", root.display_name),
                            match elsewhere {
                                Some((folder, other)) => format!(
                                    "A copy is in '{folder}' at '{other}'. Rescan the folder to update the library."
                                ),
                                None => "No other copy is known: restore the file from a backup, or rescan the folder to record it as missing.".into(),
                            },
                        ))
                    }
                    Some((size, modified)) if size != file.size_bytes || modified != file.modified_at => Some((
                        FindingKind::Changed,
                        format!("'{path}' has changed since it was cataloged"),
                        "Rescan the folder to read it again.".into(),
                    )),
                    Some(_) if self.verify_content => {
                        let hash = inner.storage.sha256(root, &file.relative_path).await?;
                        if hash == file.content_sha256 {
                            self.progress.unchanged += 1;
                            None
                        } else {
                            let elsewhere = inner
                                .catalog
                                .other_copy(self.library, &file.content_sha256, file.location_id)
                                .await?;
                            Some((
                                FindingKind::Damaged,
                                format!("'{path}' has other content than cataloged, with the same size and time"),
                                match elsewhere {
                                    Some((folder, other)) => format!(
                                        "The disk may be failing. An intact copy is in '{folder}' at '{other}'."
                                    ),
                                    None => "The disk may be failing. Restore the file from a backup.".into(),
                                },
                            ))
                        }
                    }
                    Some(_) => {
                        self.progress.unchanged += 1;
                        None
                    }
                };
                if let Some((kind, detail, suggestion)) = finding {
                    self.found(IntegrityFinding {
                        kind,
                        storage_root_id: Some(root.id),
                        relative_path: Some(path),
                        asset_id: Some(file.asset_id),
                        detail,
                        suggestion,
                    })
                    .await?;
                }
                self.report().await;
            }
        }
        Ok(())
    }

    /// Media files in the folder that the catalog does not know (and that were
    /// not removed from it on purpose). They are only reported.
    async fn check_unlisted(&mut self, root: &StorageRoot) -> AppResult<()> {
        let inner = self.app.inner.clone();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ScanEvent>(256);
        let walker = {
            let (storage, root, cancel) = (inner.storage.clone(), root.clone(), self.cancel.clone());
            tokio::spawn(async move { storage.scan(&root, tx, cancel).await })
        };
        while let Some(event) = rx.recv().await {
            let ScanEvent::File(file) = event else { continue };
            if inner.catalog.find_location(root.id, &file.path).await?.is_some()
                || inner.catalog.find_exclusion(root.id, &file.path).await?.is_some()
            {
                continue;
            }
            self.found(IntegrityFinding {
                kind: FindingKind::Unlisted,
                storage_root_id: Some(root.id),
                relative_path: Some(file.path.as_str().to_owned()),
                asset_id: None,
                detail: format!(
                    "'{}' is in '{}' but not in the library",
                    file.path.as_str(),
                    root.display_name
                ),
                suggestion: "Rescan the folder to add it. imgstow never deletes unknown files.".into(),
            })
            .await?;
        }
        match walker.await {
            Ok(result) => result,
            Err(err) => Err(AppError::internal(format!("folder walk stopped: {err}"))),
        }
    }

    async fn found(&mut self, finding: IntegrityFinding) -> AppResult<()> {
        if finding.kind.is_problem() {
            self.progress.error_count += 1;
        } else {
            self.progress.warning_count += 1;
        }
        if self.stored + self.pending.len() as u64 >= MAX_FINDINGS {
            return Ok(());
        }
        self.pending.push(finding);
        if self.pending.len() >= BATCH {
            self.flush().await?;
        }
        Ok(())
    }

    async fn flush(&mut self) -> AppResult<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.app.inner.catalog.insert_findings(self.job, &self.pending).await?;
        self.stored += self.pending.len() as u64;
        self.pending.clear();
        Ok(())
    }

    async fn report(&mut self) {
        if self.last_report.elapsed().as_millis() >= 500 {
            self.last_report = Instant::now();
            let _ = self
                .app
                .inner
                .catalog
                .update_job_progress(self.job, &self.progress)
                .await;
            self.app.publish_job(self.job).await;
        }
    }
}
