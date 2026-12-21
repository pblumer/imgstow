//! Transfers: media copied or moved to other storage (STO-03, ADR 0049).
//!
//! A transfer copies the original of selected media (or of every medium of one
//! storage root) into a managed root: a local folder or managed S3 storage. It
//! uses the journal of imports (ADR 0030) per medium:
//! `planned -> staged -> published -> committed`, and for a move
//! `-> cleaned` (or `kept`).
//!
//! * The plan is a catalog query: the SHA-256 of every original is known. Media
//!   on the target already are left out, as are media without a readable copy.
//! * A copy is checked against the cataloged SHA-256, published without
//!   replacing anything and becomes another location of the **same asset**:
//!   its ID, marks, albums and edits stay.
//! * The XMP sidecar of the source (which other programs may have written into)
//!   travels along.
//! * A move deletes the source only after the copy is in the catalog, only in
//!   managed storage and only while the source still matches the catalog;
//!   referenced storage is never changed (the medium then has two copies).
//!
//! A crash leaves every medium in a recorded state; [`App::recover_transfers`]
//! makes it consistent at the next start, and the transfer can be continued.

use crate::error::{AppError, AppResult};
use crate::model::*;
use crate::scan::{METADATA_VERSION, prewarm_thumbnail};
use crate::service::App;
use imgstow_domain::{
    AccessMode, AssetId, Availability, JobId, JobStatus, LibraryId, LocationId, Presence, RelativeMediaPath,
    StorageRootId, TransferId,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

/// Media selected for one transfer at most.
pub const MAX_TRANSFER_MEDIA: usize = 100_000;
const BATCH: u32 = 200;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
/// Sidecars larger than this are not taken along (as when reading them).
const MAX_SIDECAR_BYTES: u64 = 4 << 20;

/// Whether the source is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransferMode {
    /// Another copy; the source stays (replication).
    #[default]
    Copy,
    /// The source in managed storage is deleted after the copy is verified and
    /// in the catalog; referenced storage is never changed.
    Move,
}

impl TransferMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "copy" => Some(Self::Copy),
            "move" => Some(Self::Move),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    /// Ready to start (or interrupted, cancelled or stopped: can be continued).
    Planned,
    Copying,
    Finished,
    Discarded,
}

impl TransferStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Copying => "copying",
            Self::Finished => "finished",
            Self::Discarded => "discarded",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "planned" => Some(Self::Planned),
            "copying" => Some(Self::Copying),
            "finished" => Some(Self::Finished),
            "discarded" => Some(Self::Discarded),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransferItemState {
    Planned,
    /// Copied into the target's staging area and verified.
    Staged,
    /// At its target path; not in the catalog yet.
    Published,
    /// Another location of the asset; done for a copy.
    Committed,
    /// Moved: the source was deleted and its location removed.
    Cleaned,
    /// Moved, but the source was kept (referenced storage, or changed since
    /// it was cataloged).
    Kept,
    /// Not copied: the medium, its source or the content changed meanwhile.
    Skipped,
    Failed,
}

impl TransferItemState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Staged => "staged",
            Self::Published => "published",
            Self::Committed => "committed",
            Self::Cleaned => "cleaned",
            Self::Kept => "kept",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "planned" => Some(Self::Planned),
            "staged" => Some(Self::Staged),
            "published" => Some(Self::Published),
            "committed" => Some(Self::Committed),
            "cleaned" => Some(Self::Cleaned),
            "kept" => Some(Self::Kept),
            "skipped" => Some(Self::Skipped),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Counts of a transfer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct TransferSummary {
    /// Media to copy and their size.
    pub media: u64,
    pub bytes: u64,
    /// Copies in the catalog (moved ones included).
    pub committed: u64,
    /// Moved: source deleted.
    pub cleaned: u64,
    /// Moved, but the source was kept.
    pub kept: u64,
    pub skipped: u64,
    pub failed: u64,
    /// Selected media on the target already (not copied again).
    pub already_there: u64,
    /// Selected media without a readable copy (offline or missing).
    pub unavailable: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Transfer {
    pub id: TransferId,
    pub library_id: LibraryId,
    pub target_root_id: StorageRootId,
    pub mode: TransferMode,
    pub status: TransferStatus,
    pub copy_job_id: Option<JobId>,
    pub message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    pub summary: TransferSummary,
}

/// What to transfer where.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct TransferRequest {
    /// Selected media (Live Photo videos follow their photo). Leave empty with
    /// `from_root`.
    #[serde(default)]
    pub assets: Vec<AssetId>,
    /// Every medium with a copy in this storage root.
    #[serde(default)]
    pub from_root: Option<StorageRootId>,
    /// A managed folder or managed S3 storage.
    pub target: StorageRootId,
    #[serde(default)]
    pub mode: TransferMode,
}

/// A source chosen for one medium while planning.
#[derive(Debug, Clone)]
pub struct TransferSource {
    pub asset_id: AssetId,
    /// The medium has a present copy on the target already.
    pub on_target: bool,
    /// A readable copy elsewhere, `None` when there is none.
    pub location: Option<SourceLocation>,
}

#[derive(Debug, Clone)]
pub struct SourceLocation {
    pub id: LocationId,
    pub root: StorageRootId,
    pub path: RelativeMediaPath,
    pub sidecar: Option<RelativeMediaPath>,
    pub size_bytes: u64,
    pub sha256: String,
}

/// One medium of a transfer as planned and as far as it got.
#[derive(Debug, Clone)]
pub struct TransferItem {
    pub seq: u64,
    pub id: uuid::Uuid,
    pub asset_id: AssetId,
    pub source_location_id: LocationId,
    pub source_root_id: StorageRootId,
    pub source_path: RelativeMediaPath,
    pub source_sidecar: Option<RelativeMediaPath>,
    pub size_bytes: u64,
    pub sha256: String,
    pub target_path: RelativeMediaPath,
    pub state: TransferItemState,
}

/// Outcome of one journal pass of a medium.
enum Moved {
    Done(AssetId),
    Skipped(String),
}

/// The sidecar name for a medium at `target`, named like the source's:
/// `<name>.xmp` stays `<name>.xmp`, `<stem>.xmp` stays `<stem>.xmp`.
pub(crate) fn target_sidecar(
    source: &RelativeMediaPath,
    sidecar: &RelativeMediaPath,
    target: &RelativeMediaPath,
) -> Option<RelativeMediaPath> {
    let full = format!("{}.", source.file_name()).to_lowercase();
    let name = sidecar.file_name().to_lowercase();
    let wanted = if name.starts_with(&full) {
        format!(
            "{}{}",
            target.as_str(),
            &sidecar.file_name()[source.file_name().len()..]
        )
    } else {
        let ext = sidecar.file_name().rsplit_once('.').map_or("xmp", |(_, e)| e);
        let stem = target.as_str().rsplit_once('.').map_or(target.as_str(), |(s, _)| s);
        format!("{stem}.{ext}")
    };
    RelativeMediaPath::new(wanted).ok()
}

impl App {
    pub async fn list_transfers(&self, library: LibraryId) -> AppResult<Vec<Transfer>> {
        self.require_library(library).await?;
        self.inner.catalog.list_transfers(library, 50).await
    }

    pub async fn get_transfer(&self, id: TransferId) -> AppResult<Transfer> {
        self.inner
            .catalog
            .get_transfer(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("transfer {id}")))
    }

    /// Plans a transfer from the catalog; nothing is copied yet.
    pub async fn create_transfer(&self, library: LibraryId, request: TransferRequest) -> AppResult<Transfer> {
        self.require_library(library).await?;
        match (request.assets.is_empty(), request.from_root) {
            (true, None) => {
                return Err(AppError::InvalidInput(
                    "select media or a storage root to transfer".into(),
                ));
            }
            (false, Some(_)) => {
                return Err(AppError::InvalidInput(
                    "select either media or a storage root, not both".into(),
                ));
            }
            _ => {}
        }
        if request.assets.len() > MAX_TRANSFER_MEDIA {
            return Err(AppError::InvalidInput(format!(
                "at most {MAX_TRANSFER_MEDIA} media can be transferred at once"
            )));
        }
        let target = self.managed_root(library, request.target).await?;
        if let Some(from) = request.from_root {
            let root = self
                .inner
                .catalog
                .get_storage_root(from)
                .await?
                .filter(|r| r.library_id == library)
                .ok_or_else(|| AppError::NotFound(format!("storage root {from}")))?;
            if root.id == target.id {
                return Err(AppError::InvalidInput("source and target are the same storage".into()));
            }
        }
        let assets = (!request.assets.is_empty()).then_some(request.assets.as_slice());
        let sources = self
            .inner
            .catalog
            .transfer_sources(library, target.id, assets, request.from_root)
            .await?;
        // Media of other libraries are not quietly left out (ADR 0055).
        if let Some(assets) = assets {
            let found: HashSet<AssetId> = sources.iter().map(|s| s.asset_id).collect();
            if assets.iter().any(|a| !found.contains(a)) {
                return Err(AppError::NotFound("some of the media are not in this library".into()));
            }
        }
        let mut items = Vec::new();
        let mut reserved = HashSet::new();
        let (mut already_there, mut unavailable) = (0u64, 0u64);
        for source in sources {
            if source.on_target {
                already_there += 1;
                continue;
            }
            let Some(location) = source.location else {
                unavailable += 1;
                continue;
            };
            let (path, _) = self.free_target(&target, &location.path, &reserved, None).await?;
            reserved.insert(path.collision_key());
            items.push(TransferItem {
                seq: items.len() as u64 + 1,
                id: uuid::Uuid::now_v7(),
                asset_id: source.asset_id,
                source_location_id: location.id,
                source_root_id: location.root,
                source_path: location.path,
                source_sidecar: location.sidecar,
                size_bytes: location.size_bytes,
                sha256: location.sha256,
                target_path: path,
                state: TransferItemState::Planned,
            });
        }
        let transfer = Transfer {
            id: TransferId::new(),
            library_id: library,
            target_root_id: target.id,
            mode: request.mode,
            status: if items.is_empty() {
                TransferStatus::Finished
            } else {
                TransferStatus::Planned
            },
            copy_job_id: None,
            message: None,
            created_at: OffsetDateTime::now_utc(),
            summary: TransferSummary {
                already_there,
                unavailable,
                ..TransferSummary::default()
            },
        };
        self.inner.catalog.insert_transfer(&transfer, &items).await?;
        self.inner
            .catalog
            .append_audit(
                "transfer.plan",
                &transfer.id.to_string(),
                json!({
                    "library": library.to_string(),
                    "target": target.id.to_string(),
                    "mode": request.mode.as_str(),
                    "media": items.len(),
                }),
            )
            .await?;
        self.get_transfer(transfer.id).await
    }

    /// Copies a planned transfer; also continues an interrupted one.
    pub async fn start_transfer(&self, id: TransferId) -> AppResult<Transfer> {
        let transfer = self.get_transfer(id).await?;
        if transfer.status != TransferStatus::Planned {
            return Err(AppError::Conflict(format!(
                "the transfer is {} and cannot be started",
                transfer.status.as_str()
            )));
        }
        let target = self.managed_root(transfer.library_id, transfer.target_root_id).await?;
        if let Some(active) = self.inner.catalog.active_job_for_root(target.id).await? {
            return Err(AppError::Conflict(format!(
                "the target storage is busy (job {active}); try again when it has finished"
            )));
        }
        let s = &transfer.summary;
        let done = s.committed + s.skipped + s.failed;
        let left = s.media.saturating_sub(done);
        let needed = if s.media == 0 {
            0
        } else {
            u64::try_from(u128::from(s.bytes) * u128::from(left) / u128::from(s.media)).unwrap_or(u64::MAX)
        };
        self.ensure_writable_root(&target, needed).await?;
        let job = self.new_job(JobKind::Transfer, transfer.library_id, target.id).await?;
        self.inner
            .catalog
            .set_transfer_status(id, TransferStatus::Copying, Some(job.id), None)
            .await?;
        self.inner
            .catalog
            .append_audit("transfer.start", &id.to_string(), json!({ "job": job.id.to_string() }))
            .await?;
        // Read before the copy starts: a short transfer may finish first.
        let started = self.get_transfer(id).await?;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let mode = transfer.mode;
        tokio::spawn(async move {
            app.run_transfer(id, mode, &target, job.id, cancel).await;
            app.unregister_job(job.id);
        });
        Ok(started)
    }

    /// Drops a transfer that is not copying. Copies already made stay.
    pub async fn discard_transfer(&self, id: TransferId) -> AppResult<Transfer> {
        let transfer = self.get_transfer(id).await?;
        if transfer.status != TransferStatus::Planned {
            return Err(AppError::Conflict(format!(
                "the transfer is {} and cannot be discarded",
                transfer.status.as_str()
            )));
        }
        if let Some(target) = self.inner.catalog.get_storage_root(transfer.target_root_id).await? {
            let mut after = None;
            loop {
                let items = self.inner.catalog.pending_transfer_items(id, after, BATCH).await?;
                let Some(last) = items.last() else { break };
                after = Some(last.seq);
                for item in items.iter().filter(|i| i.state == TransferItemState::Staged) {
                    let _ = self.inner.storage.discard_staged(&target, &item.id.to_string()).await;
                }
            }
        }
        self.inner
            .catalog
            .set_transfer_status(id, TransferStatus::Discarded, None, None)
            .await?;
        self.inner
            .catalog
            .append_audit("transfer.discard", &id.to_string(), json!({}))
            .await?;
        self.get_transfer(id).await
    }

    async fn run_transfer(
        &self,
        id: TransferId,
        mode: TransferMode,
        target: &StorageRoot,
        job: JobId,
        cancel: CancellationToken,
    ) {
        let inner = &self.inner;
        let summary = inner.catalog.get_transfer(id).await.ok().flatten().map(|t| t.summary);
        let mut progress = JobProgress::default();
        if let Some(s) = &summary {
            progress.discovered = s.media;
            progress.added = s.committed;
            progress.unchanged = s.skipped;
            progress.processed = s.committed + s.skipped;
        }
        let result = self.transfer_all(id, mode, target, job, &cancel, &mut progress).await;
        if let Err(err) = inner.catalog.pair_live_photos(target.library_id).await {
            tracing::warn!(%err, "Live Photo pairs could not be updated");
        }
        let (status, job_status, message) = match result {
            Err(err) => (
                TransferStatus::Planned,
                JobStatus::Failed,
                Some(format!(
                    "stopped; copies made so far are kept and the transfer can be continued ({err})"
                )),
            ),
            Ok(()) if cancel.is_cancelled() => (
                TransferStatus::Planned,
                JobStatus::Cancelled,
                Some("cancelled; copies made so far are kept and the transfer can be continued".to_owned()),
            ),
            Ok(()) if progress.error_count > 0 => (TransferStatus::Finished, JobStatus::CompletedWithErrors, None),
            Ok(()) => (TransferStatus::Finished, JobStatus::Succeeded, None),
        };
        let _ = inner
            .catalog
            .set_transfer_status(id, status, None, message.as_deref())
            .await;
        self.finish(job, job_status, &progress, message.as_deref()).await;
        let _ = inner
            .catalog
            .append_audit(
                "transfer.finish",
                &id.to_string(),
                json!({
                    "job": job.to_string(),
                    "status": job_status.as_str(),
                    "copied": progress.added,
                    "skipped": progress.unchanged,
                    "errors": progress.error_count,
                }),
            )
            .await;
        // The copies get their sidecars with the current marks (ADR 0038).
        self.request_sidecar_sync();
    }

    async fn transfer_all(
        &self,
        id: TransferId,
        mode: TransferMode,
        target: &StorageRoot,
        job: JobId,
        cancel: &CancellationToken,
        progress: &mut JobProgress,
    ) -> AppResult<()> {
        let inner = &self.inner;
        let mut after = None;
        let mut last_report = Instant::now();
        let mut changed = Vec::new();
        loop {
            let items = inner.catalog.pending_transfer_items(id, after, BATCH).await?;
            let Some(last) = items.last() else { break };
            after = Some(last.seq);
            for item in items {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                let was_committed = item.state == TransferItemState::Committed;
                match self.transfer_item(id, mode, target, job, item.clone()).await {
                    Ok(Moved::Done(asset)) => {
                        if !was_committed {
                            progress.added += 1;
                            progress.processed += 1;
                            prewarm_thumbnail(self, asset);
                        }
                        changed.push(asset);
                    }
                    Ok(Moved::Skipped(reason)) => {
                        progress.unchanged += 1;
                        progress.processed += 1;
                        progress.warning_count += 1;
                        let _ = inner
                            .catalog
                            .add_job_issue(job, IssueSeverity::Warning, item.source_path.as_str(), &reason)
                            .await;
                    }
                    Err(err @ AppError::Unavailable(_)) => {
                        // The target or a source went away: stop; the transfer
                        // can be continued later.
                        return Err(err);
                    }
                    Err(err) => {
                        progress.error_count += 1;
                        progress.processed += 1;
                        let message = err.to_string();
                        let _ = inner
                            .catalog
                            .set_transfer_item_state(id, item.seq, TransferItemState::Failed, Some(&message))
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
                    self.publish_assets(target.library_id, std::mem::take(&mut changed));
                    last_report = Instant::now();
                }
            }
        }
        self.publish_assets(target.library_id, changed);
        Ok(())
    }

    /// The source location of an item, if it is still the planned one.
    async fn transfer_source(&self, item: &TransferItem) -> AppResult<Result<(StorageRoot, KnownLocation), String>> {
        let Some(root) = self.inner.catalog.get_storage_root(item.source_root_id).await? else {
            return Ok(Err("its storage was removed from the library".into()));
        };
        match self.inner.catalog.find_location(root.id, &item.source_path).await? {
            Some(known)
                if known.id == item.source_location_id
                    && known.presence == Presence::Present
                    && known.content_sha256 == item.sha256 =>
            {
                Ok(Ok((root, known)))
            }
            _ => Ok(Err(
                "it changed or went missing since the transfer was planned; plan again to include it".into(),
            )),
        }
    }

    /// Moves one medium through the journal, from its recorded state.
    async fn transfer_item(
        &self,
        id: TransferId,
        mode: TransferMode,
        target: &StorageRoot,
        job: JobId,
        mut item: TransferItem,
    ) -> AppResult<Moved> {
        let inner = &self.inner;
        let storage = &inner.storage;
        let staging = item.id.to_string();
        let seq = item.seq;
        let skip = |reason: String| {
            let staging = staging.clone();
            async move {
                let _ = storage.discard_staged(target, &staging).await;
                inner
                    .catalog
                    .set_transfer_item_state(id, seq, TransferItemState::Skipped, Some(&reason))
                    .await?;
                Ok::<_, AppError>(Moved::Skipped(reason))
            }
        };
        let mut just_published = false;

        if matches!(item.state, TransferItemState::Planned | TransferItemState::Staged) {
            let (source, _) = match self.transfer_source(&item).await? {
                Ok(found) => found,
                Err(reason) => return skip(reason).await,
            };
            if inner.catalog.get_asset(item.asset_id).await?.is_none() {
                return skip("the medium was removed from the library".into()).await;
            }
            if item.state == TransferItemState::Staged
                && storage.staged_sha256(target, &staging).await?.as_deref() != Some(item.sha256.as_str())
            {
                storage.discard_staged(target, &staging).await?;
                item.state = TransferItemState::Planned;
            }
            if item.state == TransferItemState::Planned {
                storage.discard_staged(target, &staging).await?;
                let read = storage.stage_copy(&source, &item.source_path, target, &staging).await?;
                if read != item.sha256 {
                    storage.discard_staged(target, &staging).await?;
                    return Err(AppError::Conflict(format!(
                        "'{}' has other content than when it was cataloged; scan its storage again",
                        item.source_path.as_str()
                    )));
                }
                if storage.staged_sha256(target, &staging).await?.as_deref() != Some(item.sha256.as_str()) {
                    storage.discard_staged(target, &staging).await?;
                    return Err(AppError::Internal(
                        "the copy could not be verified; nothing was kept".into(),
                    ));
                }
                inner
                    .catalog
                    .set_transfer_item_state(id, item.seq, TransferItemState::Staged, None)
                    .await?;
                item.state = TransferItemState::Staged;
            }
            let mut attempts = 0;
            loop {
                match storage.publish_staged(target, &staging, &item.target_path).await {
                    Ok(()) => break,
                    Err(AppError::Conflict(_)) if attempts < 3 => {
                        attempts += 1;
                        let (path, _) = self
                            .free_target(target, &item.target_path, &HashSet::new(), None)
                            .await?;
                        inner.catalog.retarget_transfer_item(id, item.seq, &path).await?;
                        item.target_path = path;
                    }
                    Err(err) => return Err(err),
                }
            }
            inner
                .catalog
                .set_transfer_item_state(id, item.seq, TransferItemState::Published, None)
                .await?;
            item.state = TransferItemState::Published;
            just_published = true;
        }

        if item.state == TransferItemState::Published {
            if !just_published && storage.sha256(target, &item.target_path).await? != item.sha256 {
                return Err(AppError::Conflict(format!(
                    "'{}' in the target has other content than the transferred original",
                    item.target_path.as_str()
                )));
            }
            self.commit_transfer(id, target, job, &item).await?;
            item.state = TransferItemState::Committed;
        }

        if item.state == TransferItemState::Committed && mode == TransferMode::Move {
            self.clean_source(id, &item).await?;
        }
        Ok(Moved::Done(item.asset_id))
    }

    /// Enters a published copy as another location of its asset, with the
    /// source's sidecar next to it.
    async fn commit_transfer(
        &self,
        id: TransferId,
        target: &StorageRoot,
        job: JobId,
        item: &TransferItem,
    ) -> AppResult<()> {
        let inner = &self.inner;
        let storage = &inner.storage;
        if let Some(known) = inner.catalog.find_location(target.id, &item.target_path).await? {
            // A scan of the target cataloged it already.
            if known.asset_id != item.asset_id {
                return Err(AppError::Conflict(format!(
                    "'{}' in the target was cataloged as another medium",
                    item.target_path.as_str()
                )));
            }
            inner
                .catalog
                .set_transfer_item_state(id, item.seq, TransferItemState::Committed, None)
                .await?;
            return Ok(());
        }
        let mut sidecar = None;
        if let (Some(source_sidecar), Some(path)) = (
            &item.source_sidecar,
            item.source_sidecar
                .as_ref()
                .and_then(|s| target_sidecar(&item.source_path, s, &item.target_path)),
        ) {
            let copied = async {
                let root = inner
                    .catalog
                    .get_storage_root(item.source_root_id)
                    .await?
                    .ok_or_else(|| AppError::NotFound("the source storage".into()))?;
                let bytes = storage.read_sidecar(&root, source_sidecar, MAX_SIDECAR_BYTES).await?;
                storage.write_sidecar(target, &path, bytes).await
            }
            .await;
            match copied {
                Ok(written) => sidecar = Some(written),
                Err(err) => {
                    let _ = inner
                        .catalog
                        .add_job_issue(
                            job,
                            IssueSeverity::Warning,
                            item.source_path.as_str(),
                            &format!("the sidecar was not taken along: {err}"),
                        )
                        .await;
                }
            }
        }
        let (size_bytes, modified_at) = storage.stat(target, &item.target_path).await?;
        let location = NewLocation {
            id: LocationId::new(),
            asset_id: item.asset_id,
            storage_root_id: target.id,
            relative_path: item.target_path.clone(),
            size_bytes,
            modified_at,
            content_sha256: item.sha256.clone(),
            metadata_version: METADATA_VERSION,
            sidecar,
        };
        inner.catalog.commit_transfer_item(id, item.seq, &location, job).await
    }

    /// After a move: deletes the source in managed storage if it still
    /// matches the catalog, with its sidecar, and removes its location.
    async fn clean_source(&self, id: TransferId, item: &TransferItem) -> AppResult<()> {
        let inner = &self.inner;
        let storage = &inner.storage;
        let keep = |reason: &'static str| async move {
            inner
                .catalog
                .set_transfer_item_state(id, item.seq, TransferItemState::Kept, Some(reason))
                .await
        };
        let Some(root) = inner.catalog.get_storage_root(item.source_root_id).await? else {
            return keep("its storage was removed from the library").await;
        };
        if root.access_mode != AccessMode::ReadWrite {
            return keep("referenced storage is never changed; the original stays there").await;
        }
        let Some(known) = inner.catalog.find_location(root.id, &item.source_path).await? else {
            // Deleted already (a crash after the deletion): nothing left to do.
            return inner
                .catalog
                .set_transfer_item_state(id, item.seq, TransferItemState::Cleaned, None)
                .await;
        };
        if known.id != item.source_location_id || known.content_sha256 != item.sha256 {
            return keep("the source changed since it was cataloged; it was kept").await;
        }
        if root.availability == Availability::Offline {
            storage.check_available(&root).await?;
        }
        match storage
            .delete_managed_file(&root, &item.source_path, known.size_bytes, known.modified_at)
            .await?
        {
            FileDeletion::Deleted | FileDeletion::Gone => {}
            FileDeletion::Changed => {
                return keep("the source changed since it was cataloged; it was kept").await;
            }
        }
        if let Some(sidecar) = &known.sidecar
            && let Ok(Some((size, modified))) = storage.stat_file(&root, &sidecar.path).await
        {
            let _ = storage.delete_managed_file(&root, &sidecar.path, size, modified).await;
        }
        inner.catalog.clean_transfer_item(id, item.seq, known.id).await
    }

    /// After a restart: every interrupted transfer is brought to a consistent
    /// state and can be continued. Returns how many were interrupted.
    pub async fn recover_transfers(&self) -> AppResult<u64> {
        let inner = &self.inner;
        let interrupted = inner.catalog.transfers_with_status(TransferStatus::Copying).await?;
        for transfer in &interrupted {
            if let Some(target) = inner.catalog.get_storage_root(transfer.target_root_id).await? {
                let mut after = None;
                loop {
                    let items = inner.catalog.pending_transfer_items(transfer.id, after, BATCH).await?;
                    let Some(last) = items.last() else { break };
                    after = Some(last.seq);
                    for item in items {
                        // Staged copies are dropped; published ones are checked
                        // and committed when the transfer continues.
                        if matches!(item.state, TransferItemState::Planned | TransferItemState::Staged) {
                            let _ = inner.storage.discard_staged(&target, &item.id.to_string()).await;
                            if item.state == TransferItemState::Staged {
                                inner
                                    .catalog
                                    .set_transfer_item_state(transfer.id, item.seq, TransferItemState::Planned, None)
                                    .await?;
                            }
                        }
                    }
                }
            }
            inner
                .catalog
                .set_transfer_status(
                    transfer.id,
                    TransferStatus::Planned,
                    None,
                    Some("interrupted; copies made so far are kept and the transfer can be continued"),
                )
                .await?;
        }
        Ok(interrupted.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(path: &str) -> RelativeMediaPath {
        RelativeMediaPath::new(path).unwrap()
    }

    #[test]
    fn sidecars_keep_their_naming() {
        assert_eq!(
            target_sidecar(&p("a/IMG_1.jpg"), &p("a/IMG_1.jpg.xmp"), &p("b/IMG_1 (2).jpg")),
            Some(p("b/IMG_1 (2).jpg.xmp"))
        );
        assert_eq!(
            target_sidecar(&p("a/IMG_1.jpg"), &p("a/IMG_1.XMP"), &p("b/IMG_1.jpg")),
            Some(p("b/IMG_1.XMP"))
        );
        assert_eq!(
            target_sidecar(&p("a/IMG_1.CR3"), &p("a/IMG_1.cr3.xmp"), &p("IMG_1.CR3")),
            Some(p("IMG_1.CR3.xmp"))
        );
    }
}
