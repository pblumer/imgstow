//! Incremental, idempotent scan of a referenced storage root.
//!
//! Safety rules implemented here:
//! * Originals are only read.
//! * An unreachable root fails the scan; nothing is marked missing.
//! * Locations are marked missing only after a complete walk without walk
//!   problems of a root that is still reachable at the end of the scan, and
//!   only if the walk found at least one media file (an unmounted mount point
//!   looks like an empty folder).
//! * Nothing is ever deleted from the catalog by a scan.
//! * A changed file keeps its asset identity; the change is audited.
//! * A paused or interrupted scan continues as the same job: files it saw
//!   (`last_seen_job`) are skipped, so their marks are its checkpoints.
//! * Files left out by the folder's filter rules are not read, and cataloged
//!   ones there are not marked missing (ADR 0024).

use crate::AppError;
use crate::localtime::to_local;
use crate::model::*;
use crate::ports::{DiscoveredFile, ScanEvent};
use crate::service::App;
use crate::thumbnails::THUMBNAIL_EDGE;
use imgstow_domain::{AssetId, Availability, CaptureTime, CaptureTimeSource, JobId, JobStatus, LocationId};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);

enum Outcome {
    Added(AssetId),
    Updated(AssetId),
    Unchanged,
    /// Seen by this job before it was paused or interrupted.
    AlreadySeen,
}

/// Runs a scan. `resume` holds the counts of the job so far when it
/// continues; walk counts (discovered, processed) start again from zero.
pub(crate) async fn run_scan(
    app: App,
    job: JobId,
    root: StorageRoot,
    cancel: CancellationToken,
    resume: Option<JobProgress>,
) {
    let inner = &app.inner;
    let mut progress = resume.unwrap_or_default();

    if let Err(err) = inner.storage.check_available(&root).await {
        let _ = inner
            .catalog
            .set_root_availability(root.id, Availability::Offline)
            .await;
        let message = format!("folder is not reachable; nothing was changed in the library ({err})");
        let _ = inner
            .catalog
            .finish_job(job, JobStatus::Failed, &progress, Some(&message))
            .await;
        app.publish_job(job).await;
        return;
    }
    let _ = inner.catalog.set_root_availability(root.id, Availability::Online).await;

    let (tx, mut rx) = tokio::sync::mpsc::channel::<ScanEvent>(256);
    let walker = {
        let storage = inner.storage.clone();
        let root = root.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move { storage.scan(&root, tx, cancel).await })
    };

    // Files are hashed and their metadata read concurrently (bounded); events
    // are only taken from the walker while a slot is free (back-pressure).
    let concurrency = inner.config.scan_concurrency.max(1);
    let inserts = Arc::new(tokio::sync::Mutex::new(()));
    let mut tasks: JoinSet<(DiscoveredFile, Result<Outcome, AppError>)> = JoinSet::new();
    let mut events_open = true;
    let mut walk_complete = true;
    let mut last_report = Instant::now();
    while events_open || !tasks.is_empty() {
        tokio::select! {
            () = cancel.cancelled() => {
                // A pause lets the files in progress finish, so that every file
                // this job marked as seen is also counted (resume skips them).
                let pausing = inner.pausing.lock().is_ok_and(|p| p.contains(&job));
                if !pausing {
                    tasks.abort_all();
                }
                break;
            }
            Some(joined) = tasks.join_next(), if !tasks.is_empty() => {
                tally(&app, job, &mut progress, joined).await;
            }
            event = rx.recv(), if events_open && tasks.len() < concurrency => match event {
                None => events_open = false,
                Some(ScanEvent::File(file)) => {
                    progress.discovered += 1;
                    let (app, root, inserts) = (app.clone(), root.clone(), inserts.clone());
                    tasks.spawn(async move {
                        let started = std::time::Instant::now();
                        let result = process_file(&app, job, &root, &file, &inserts).await;
                        crate::metrics::Metrics::time(&app.inner.metrics.scan_file, started.elapsed());
                        (file, result)
                    });
                }
                Some(ScanEvent::Problem { item, message }) => {
                    walk_complete = false;
                    progress.error_count += 1;
                    let _ = inner
                        .catalog
                        .add_job_issue(job, IssueSeverity::Error, &item, &message)
                        .await;
                }
                Some(ScanEvent::Skipped { item, message }) => {
                    progress.warning_count += 1;
                    let _ = inner
                        .catalog
                        .add_job_issue(job, IssueSeverity::Warning, &item, &message)
                        .await;
                }
            },
        }
        if last_report.elapsed() >= PROGRESS_INTERVAL {
            let _ = inner.catalog.update_job_progress(job, &progress).await;
            app.publish_job(job).await;
            last_report = Instant::now();
        }
    }
    // Wait for the remaining tasks, so that no write of this scan happens after
    // it ends; files that were finished still count.
    while let Some(joined) = tasks.join_next().await {
        if joined.as_ref().is_err_and(tokio::task::JoinError::is_cancelled) {
            continue;
        }
        tally(&app, job, &mut progress, joined).await;
    }
    // Drain the walker. A cancelled walker returns quickly.
    drop(rx);
    let walk_result = walker.await;

    if cancel.is_cancelled() {
        let paused = inner.pausing.lock().is_ok_and(|p| p.contains(&job));
        let (status, message) = if paused {
            (
                JobStatus::Paused,
                "paused; resume to continue where it stopped (cataloged items are kept)",
            )
        } else {
            (JobStatus::Cancelled, "cancelled; already cataloged items are kept")
        };
        let _ = inner.catalog.finish_job(job, status, &progress, Some(message)).await;
        app.publish_job(job).await;
        if paused {
            let _ = inner
                .catalog
                .append_audit("scan.pause", &root.id.to_string(), json!({ "job": job.to_string() }))
                .await;
        }
        return;
    }
    match walk_result {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            let message = format!("scan aborted: {err}");
            let _ = inner
                .catalog
                .finish_job(job, JobStatus::Failed, &progress, Some(&message))
                .await;
            app.publish_job(job).await;
            return;
        }
        Err(err) => {
            let message = format!("scan worker failed: {err}");
            let _ = inner
                .catalog
                .finish_job(job, JobStatus::Failed, &progress, Some(&message))
                .await;
            app.publish_job(job).await;
            return;
        }
    }

    // Re-check reachability before drawing conclusions about absent files.
    let still_available = inner.storage.check_available(&root).await.is_ok();
    let mut message = None;
    if !still_available {
        let _ = inner
            .catalog
            .set_root_availability(root.id, Availability::Offline)
            .await;
        message = Some("folder became unreachable during the scan; no files were marked missing".to_owned());
    } else if !walk_complete {
        message = Some("some folders could not be read; no files were marked missing".to_owned());
    } else if progress.discovered == 0 {
        // An unmounted mount point or an emptied network share looks like an
        // empty folder. Never conclude from an empty walk that everything is gone.
        message = Some("no media files were found; existing entries were left unchanged".to_owned());
    } else {
        match mark_missing(&app, &root, job).await {
            Ok(n) => progress.missing = n,
            Err(err) => {
                progress.error_count += 1;
                message = Some(format!("could not update missing files: {err}"));
            }
        }
        let _ = inner.catalog.set_root_scanned(root.id, OffsetDateTime::now_utc()).await;
    }

    // Live Photo pairs follow the files (ADR 0045).
    if let Err(err) = inner.catalog.pair_live_photos(root.library_id).await {
        tracing::warn!(%err, "Live Photo pairs could not be updated");
    }

    let status = if progress.error_count > 0 || !still_available {
        JobStatus::CompletedWithErrors
    } else {
        JobStatus::Succeeded
    };
    let _ = inner
        .catalog
        .finish_job(job, status, &progress, message.as_deref())
        .await;
    app.publish_job(job).await;
    if root.access_mode == imgstow_domain::AccessMode::ReadWrite {
        app.request_sidecar_sync();
    }
    app.request_similar_hashing();
    let _ = inner
        .catalog
        .append_audit(
            "scan.finish",
            &root.id.to_string(),
            json!({
                "job": job.to_string(),
                "status": status.as_str(),
                "added": progress.added,
                "updated": progress.updated,
                "unchanged": progress.unchanged,
                "missing": progress.missing,
                "errors": progress.error_count,
            }),
        )
        .await;
}

/// Counts the outcome of one file task.
async fn tally(
    app: &App,
    job: JobId,
    progress: &mut JobProgress,
    joined: Result<(DiscoveredFile, Result<Outcome, AppError>), tokio::task::JoinError>,
) {
    let inner = &app.inner;
    let (item, result) = match joined {
        Ok((file, result)) => (file.path.as_str().to_owned(), result),
        Err(err) => ("(scan task)".to_owned(), Err(AppError::internal(err))),
    };
    match result {
        Ok(Outcome::Added(asset)) => {
            progress.added += 1;
            prewarm_thumbnail(app, asset);
        }
        Ok(Outcome::Updated(asset)) => {
            progress.updated += 1;
            prewarm_thumbnail(app, asset);
        }
        Ok(Outcome::Unchanged) => progress.unchanged += 1,
        Ok(Outcome::AlreadySeen) => {}
        Err(err) => {
            progress.error_count += 1;
            let _ = inner
                .catalog
                .add_job_issue(job, IssueSeverity::Error, &item, &err.to_string())
                .await;
        }
    }
    progress.processed += 1;
}

/// Marks present files this scan did not see as missing, except files the
/// folder's filter rules leave out: they are no longer looked at, not gone.
async fn mark_missing(app: &App, root: &StorageRoot, job: JobId) -> Result<u64, AppError> {
    let catalog = &app.inner.catalog;
    if root.scan_filter.is_empty() {
        return catalog.mark_unseen_missing(root.id, job).await;
    }
    let unseen = catalog.unseen_locations(root.id, job).await?;
    let gone: Vec<LocationId> = unseen
        .into_iter()
        .filter(|(_, path)| !root.scan_filter.leaves_out(path))
        .map(|(id, _)| id)
        .collect();
    let mut marked = 0;
    for chunk in gone.chunks(5000) {
        marked += catalog.mark_locations_missing(chunk).await?;
    }
    Ok(marked)
}

/// Version of the metadata extraction. Raise it when extraction or derived
/// values change; the next scan then re-reads metadata of unchanged files
/// (without hashing them again).
///
/// 1: file modification times are kept in the local time zone instead of UTC.
/// 2: title, description, creator, copyright, keywords and rating from XMP,
///    IPTC-IIM and XMP sidecars (ADR 0021).
/// 3: capture time, camera, lens and position of every RAW format; before,
///    only DNG had them and the others their file time (ADR 0076).
pub const METADATA_VERSION: u32 = 3;

async fn process_file(
    app: &App,
    job: JobId,
    root: &StorageRoot,
    file: &DiscoveredFile,
    inserts: &tokio::sync::Mutex<()>,
) -> Result<Outcome, AppError> {
    let inner = &app.inner;
    let known = inner.catalog.find_location(root.id, &file.path).await?;

    // A file whose medium was removed from the catalog stays out while it is
    // unchanged; a changed file is a new medium.
    if known.is_none()
        && let Some(excluded) = inner.catalog.find_exclusion(root.id, &file.path).await?
    {
        if excluded.size_bytes == file.size_bytes && excluded.modified_at == file.modified_at {
            return Ok(Outcome::Unchanged);
        }
        inner.catalog.remove_exclusion(root.id, &file.path).await?;
    }

    let same_stat = known
        .as_ref()
        .is_some_and(|k| k.size_bytes == file.size_bytes && k.modified_at == file.modified_at);
    // A sidecar that appeared, changed or disappeared means reading the
    // metadata again, but not hashing the file.
    let metadata_current = known
        .as_ref()
        .is_some_and(|k| k.metadata_version >= METADATA_VERSION && k.sidecar == file.sidecar);
    // Resumed scan: this job saw the file before it stopped (and counted it).
    if known.as_ref().is_some_and(|k| k.last_seen_job == Some(job)) && same_stat && metadata_current {
        return Ok(Outcome::AlreadySeen);
    }

    if let Some(known) = &known
        && same_stat
        && metadata_current
    {
        inner
            .catalog
            .mark_location_seen(known.id, job, file.size_bytes, file.modified_at)
            .await?;
        return Ok(Outcome::Unchanged);
    }

    // Unchanged size and modification time: the content is trusted to be the
    // same, only the metadata is read again.
    let sha256 = match &known {
        Some(known) if same_stat => known.content_sha256.clone(),
        _ => inner.storage.sha256(root, &file.path).await?,
    };
    if let Some(known) = &known
        && known.content_sha256 == sha256
        && metadata_current
    {
        // Only the timestamp changed (e.g. copied back from a backup).
        inner
            .catalog
            .mark_location_seen(known.id, job, file.size_bytes, file.modified_at)
            .await?;
        return Ok(Outcome::Unchanged);
    }

    let local = inner.storage.local_file(root, &file.path).await?;
    let mut metadata = match inner.metadata.read(&local, file.format).await {
        Ok(m) => m,
        Err(err) => ExtractedMetadata {
            warnings: vec![format!("metadata could not be read: {err}")],
            ..ExtractedMetadata::default()
        },
    };
    if let Some(sidecar) = &file.sidecar {
        match read_sidecar(app, root, sidecar).await {
            Ok(descriptive) => apply_sidecar(&mut metadata, descriptive),
            Err(err) => metadata
                .warnings
                .push(format!("sidecar '{}' was not read: {err}", sidecar.path.as_str())),
        }
    }
    for warning in metadata.warnings.drain(..) {
        inner
            .catalog
            .add_job_issue(job, IssueSeverity::Warning, file.path.as_str(), &warning)
            .await?;
    }
    let capture = capture_time(&metadata, file.modified_at);

    match known {
        Some(known) => {
            inner
                .catalog
                .update_location_content(
                    known.id,
                    known.asset_id,
                    file.format,
                    &metadata,
                    &capture,
                    file.size_bytes,
                    file.modified_at,
                    &sha256,
                    job,
                    METADATA_VERSION,
                    file.sidecar.as_ref(),
                )
                .await?;
            if known.content_sha256 == sha256 {
                // Only the metadata was refreshed; the file itself is unchanged.
                return Ok(Outcome::Unchanged);
            }
            inner
                .catalog
                .append_audit(
                    "asset.external_change",
                    &known.asset_id.to_string(),
                    json!({ "location": known.id.to_string(), "previous_sha256": known.content_sha256, "sha256": sha256 }),
                )
                .await?;
            Ok(Outcome::Updated(known.asset_id))
        }
        None => {
            // Collision check and insert of concurrent new files must not interleave.
            let _guard = inserts.lock().await;
            if let Some(other) = inner.catalog.find_colliding_path(root.id, &file.path).await? {
                inner
                    .catalog
                    .add_job_issue(
                        job,
                        IssueSeverity::Warning,
                        file.path.as_str(),
                        &format!("name differs from '{other}' only by letter case or Unicode form; the two files collide on Windows and macOS"),
                    )
                    .await?;
            }
            let asset = NewAsset {
                id: AssetId::new(),
                library_id: root.library_id,
                kind: file.format.kind(),
                format: file.format,
                metadata,
                capture_time: capture,
            };
            let location = NewLocation {
                id: LocationId::new(),
                asset_id: asset.id,
                storage_root_id: root.id,
                relative_path: file.path.clone(),
                size_bytes: file.size_bytes,
                modified_at: file.modified_at,
                content_sha256: sha256,
                metadata_version: METADATA_VERSION,
                sidecar: file.sidecar.clone(),
            };
            inner.catalog.insert_asset_with_location(&asset, &location, job).await?;
            Ok(Outcome::Added(asset.id))
        }
    }
}

/// The values of an XMP sidecar over the file's (ADR 0021, 0052): descriptive
/// fields, and capture time and position where the sidecar has them (Apple
/// Photos writes a changed time or place only there).
pub(crate) fn apply_sidecar(metadata: &mut ExtractedMetadata, sidecar: DescriptiveMetadata) {
    if let Some(taken) = sidecar.taken {
        metadata.capture_time = Some(taken);
    }
    if sidecar.position.is_some() {
        metadata.gps = sidecar.position;
    }
    let mut descriptive = std::mem::take(&mut metadata.descriptive).overlay(sidecar);
    // Embedded XMP never sets these; they are applied above.
    descriptive.taken = None;
    descriptive.position = None;
    metadata.descriptive = descriptive;
}

/// Descriptive metadata of an XMP sidecar, read through the storage port (confined
/// to the root, size-limited) and parsed by the metadata reader.
async fn read_sidecar(app: &App, root: &StorageRoot, sidecar: &SidecarFile) -> Result<DescriptiveMetadata, AppError> {
    let bytes = app
        .inner
        .storage
        .read_sidecar(root, &sidecar.path, crate::ports::MAX_SIDECAR_BYTES)
        .await?;
    app.inner.metadata.parse_sidecar(&bytes)
}

/// Capture time of a medium: from its metadata, else the file's modification
/// time, else the moment it is cataloged.
pub(crate) fn capture_time(metadata: &ExtractedMetadata, modified_at: Option<OffsetDateTime>) -> CaptureTime {
    metadata
        .capture_time
        .or_else(|| modified_at.map(|m| CaptureTime::from_instant(to_local(m), CaptureTimeSource::FileModified)))
        .unwrap_or_else(|| CaptureTime::from_instant(to_local(OffsetDateTime::now_utc()), CaptureTimeSource::Cataloged))
}

/// Renders the thumbnail in the background when a render slot is free, so that
/// the first images become visible while the scan is still running. The scan
/// never waits for thumbnails: when all slots are busy the thumbnail is rendered
/// later, on demand, when it becomes visible.
pub(crate) fn prewarm_thumbnail(app: &App, asset: AssetId) {
    let Ok(permit) = app.inner.thumbnail_slots.clone().try_acquire_owned() else {
        return;
    };
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(err) = app.render_thumbnail_with_permit(asset, THUMBNAIL_EDGE, permit).await {
            tracing::debug!(%asset, error = %err, "thumbnail pre-generation failed");
        }
    });
}
