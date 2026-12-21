//! Trash (LIB-03.6). Media in the trash are hidden from every view and can be
//! restored. After the library's retention period, or on request, they are
//! removed from the catalog; scans leave their files out while they stay
//! unchanged. Only on an explicit request are their copies in managed folders
//! deleted too, through the deletion journal (ADR 0028); files in referenced
//! folders are never deleted.

use crate::error::{AppError, AppResult};
use crate::model::{FileDeletion, Library, ManagedCopy, PurgePreview, TrashResult};
use crate::ports::RootMarker;
use crate::service::{App, MAX_BATCH_ITEMS};
use imgstow_domain::{AssetId, LibraryId};
use serde_json::json;
use std::time::Duration;
use time::OffsetDateTime;

/// Retention of a new library.
pub const DEFAULT_TRASH_RETENTION_DAYS: u32 = 30;
/// Longest retention that can be chosen (ten years).
pub const MAX_TRASH_RETENTION_DAYS: u32 = 3650;
/// Media removed per transaction when emptying the trash.
const PURGE_CHUNK: u32 = 1000;
/// How often expired media are removed while the host runs.
const EXPIRY_INTERVAL: Duration = Duration::from_secs(6 * 3600);

impl App {
    fn check_items(ids: &[AssetId]) -> AppResult<()> {
        if ids.is_empty() || ids.len() > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "a change applies to 1 to {MAX_BATCH_ITEMS} media at a time"
            )));
        }
        let mut seen = std::collections::HashSet::with_capacity(ids.len());
        if !ids.iter().all(|i| seen.insert(*i)) {
            return Err(AppError::InvalidInput("each medium may appear only once".into()));
        }
        Ok(())
    }

    /// Announces changed media: views, tag and album counts reload.
    fn publish_trash(&self, library: LibraryId, ids: Vec<AssetId>) {
        self.publish_assets(library, ids);
        self.publish_albums(library);
    }

    /// Moves media to the trash. Their files stay where they are.
    pub async fn trash_assets(&self, library: LibraryId, ids: Vec<AssetId>) -> AppResult<TrashResult> {
        self.require_library(library).await?;
        Self::check_items(&ids)?;
        let changed = self
            .inner
            .catalog
            .set_trashed(library, &ids, Some(OffsetDateTime::now_utc()))
            .await?;
        if changed > 0 {
            self.inner
                .catalog
                .append_audit("assets.trash", &library.to_string(), json!({ "count": changed }))
                .await?;
            self.publish_trash(library, ids);
        }
        Ok(TrashResult {
            changed,
            ..TrashResult::default()
        })
    }

    /// Brings media back from the trash.
    pub async fn restore_assets(&self, library: LibraryId, ids: Vec<AssetId>) -> AppResult<TrashResult> {
        self.require_library(library).await?;
        Self::check_items(&ids)?;
        let changed = self.inner.catalog.set_trashed(library, &ids, None).await?;
        if changed > 0 {
            self.inner
                .catalog
                .append_audit("assets.restore", &library.to_string(), json!({ "count": changed }))
                .await?;
            self.publish_trash(library, ids);
        }
        Ok(TrashResult {
            changed,
            ..TrashResult::default()
        })
    }

    /// Removes media in the trash from the catalog for good. Media outside the
    /// trash are left alone, so nothing can be removed without passing the trash.
    /// With `delete_files`, their copies in managed folders are deleted first;
    /// a medium whose file could not be deleted stays in the trash.
    pub async fn purge_assets(
        &self,
        library: LibraryId,
        ids: Vec<AssetId>,
        delete_files: bool,
    ) -> AppResult<TrashResult> {
        self.require_library(library).await?;
        Self::check_items(&ids)?;
        let mut result = TrashResult::default();
        let ids = if delete_files {
            self.delete_files_of(library, &ids, &mut result).await?
        } else {
            ids
        };
        result.changed = self.inner.catalog.purge_trashed(library, &ids).await?;
        self.after_purge(library, result.changed, "request", ids).await?;
        Ok(result)
    }

    /// Removes every medium in the trash from the catalog, with `delete_files`
    /// also their copies in managed folders.
    pub async fn empty_trash(&self, library: LibraryId, delete_files: bool) -> AppResult<TrashResult> {
        self.require_library(library).await?;
        if !delete_files {
            let changed = self.purge_where(library, None, "empty").await?;
            return Ok(TrashResult {
                changed,
                ..TrashResult::default()
            });
        }
        let all = self.inner.catalog.trashed_assets(library, None, u32::MAX).await?;
        let mut result = TrashResult::default();
        for chunk in all.chunks(PURGE_CHUNK as usize) {
            let ids = self.delete_files_of(library, chunk, &mut result).await?;
            let removed = self.inner.catalog.purge_trashed(library, &ids).await?;
            result.changed += removed;
            self.after_purge(library, removed, "empty", ids).await?;
        }
        Ok(result)
    }

    /// What removing these trashed media (`None`: the whole trash) would touch.
    pub async fn purge_preview(&self, library: LibraryId, ids: Option<Vec<AssetId>>) -> AppResult<PurgePreview> {
        self.require_library(library).await?;
        if let Some(ids) = &ids {
            Self::check_items(ids)?;
        }
        self.inner.catalog.purge_preview(library, ids.as_deref()).await
    }

    /// Deletes the copies of these trashed media in managed folders, journaled
    /// (ADR 0028). Returns the media that may be removed from the catalog: all
    /// but those with a file that could not be deleted.
    async fn delete_files_of(
        &self,
        library: LibraryId,
        ids: &[AssetId],
        result: &mut TrashResult,
    ) -> AppResult<Vec<AssetId>> {
        let catalog = &self.inner.catalog;
        let copies = catalog.managed_copies(library, Some(ids)).await?;
        if copies.is_empty() {
            return Ok(ids.to_vec());
        }
        // Each managed folder must be the registered one before anything is deleted.
        let mut roots = std::collections::HashMap::new();
        for copy in &copies {
            if roots.contains_key(&copy.storage_root_id) {
                continue;
            }
            let checked = match catalog.get_storage_root(copy.storage_root_id).await? {
                Some(root) => match self.inner.storage.root_marker(&root).await {
                    Ok(RootMarker::Matches) => Ok(root),
                    Ok(_) => Err(format!(
                        "'{}' is not the managed folder that was set up; is the drive connected?",
                        root.display_name
                    )),
                    Err(err) => Err(err.to_string()),
                },
                None => Err("the managed folder is no longer registered".to_owned()),
            };
            roots.insert(copy.storage_root_id, checked);
        }
        let journal = catalog.plan_file_deletions(library, &copies).await?;
        let mut blocked = std::collections::HashSet::new();
        for (copy, entry) in copies.iter().zip(journal) {
            let outcome = match &roots[&copy.storage_root_id] {
                Ok(root) => self.delete_copy(root, copy).await,
                Err(reason) => Err(reason.clone()),
            };
            let (state, message) = match outcome {
                Ok(FileDeletion::Deleted) => {
                    result.files_deleted += 1;
                    ("deleted", None)
                }
                Ok(FileDeletion::Gone) => {
                    result.files_kept += 1;
                    ("gone", Some("the file was already gone".to_owned()))
                }
                Ok(FileDeletion::Changed) => {
                    result.files_kept += 1;
                    (
                        "kept",
                        Some("the file changed since it was cataloged; it was left in place".to_owned()),
                    )
                }
                Err(reason) => {
                    result.files_failed += 1;
                    blocked.insert(copy.asset_id);
                    ("failed", Some(reason))
                }
            };
            catalog.finish_file_deletion(entry, state, message.as_deref()).await?;
        }
        catalog
            .append_audit(
                "files.delete",
                &library.to_string(),
                json!({
                    "deleted": result.files_deleted,
                    "kept": result.files_kept,
                    "failed": result.files_failed,
                }),
            )
            .await?;
        Ok(ids.iter().copied().filter(|id| !blocked.contains(id)).collect())
    }

    async fn delete_copy(&self, root: &crate::model::StorageRoot, copy: &ManagedCopy) -> Result<FileDeletion, String> {
        self.inner
            .storage
            .delete_managed_file(root, &copy.relative_path, copy.size_bytes, copy.modified_at)
            .await
            .map_err(|e| e.to_string())
    }

    /// The deletion journal of a library, newest first (1 to 1000 entries).
    pub async fn file_deletions(
        &self,
        library: LibraryId,
        limit: u32,
    ) -> AppResult<Vec<crate::model::FileDeletionEntry>> {
        self.require_library(library).await?;
        self.inner.catalog.file_deletions(library, limit.clamp(1, 1000)).await
    }

    /// Closes deletions an interrupted run left open; their media stay in the
    /// trash and can be removed again.
    pub(crate) async fn recover_file_deletions(&self) -> AppResult<u64> {
        self.inner
            .catalog
            .close_open_file_deletions("interrupted; the medium stayed in the trash, remove it again")
            .await
    }

    async fn purge_where(&self, library: LibraryId, before: Option<OffsetDateTime>, reason: &str) -> AppResult<u64> {
        let mut total = 0;
        loop {
            let ids = self.inner.catalog.trashed_assets(library, before, PURGE_CHUNK).await?;
            if ids.is_empty() {
                break;
            }
            let removed = self.inner.catalog.purge_trashed(library, &ids).await?;
            total += removed;
            self.after_purge(library, removed, reason, ids).await?;
            if removed == 0 {
                break;
            }
        }
        Ok(total)
    }

    async fn after_purge(&self, library: LibraryId, removed: u64, reason: &str, ids: Vec<AssetId>) -> AppResult<()> {
        if removed > 0 {
            self.inner
                .catalog
                .append_audit(
                    "assets.purge",
                    &library.to_string(),
                    json!({ "count": removed, "reason": reason }),
                )
                .await?;
            self.publish_trash(library, ids);
        }
        Ok(())
    }

    /// Removes media whose retention period has passed, in every library.
    pub async fn purge_expired_trash(&self) -> AppResult<u64> {
        let now = OffsetDateTime::now_utc();
        let mut total = 0;
        for library in self.inner.catalog.list_libraries().await? {
            let cutoff = now - time::Duration::days(i64::from(library.trash_retention_days));
            total += self.purge_where(library.id, Some(cutoff), "retention").await?;
        }
        if total > 0 {
            tracing::info!(
                count = total,
                "removed media from the catalog after their trash retention"
            );
        }
        Ok(total)
    }

    /// Runs the retention cleanup now and then every few hours until the host
    /// shuts down.
    pub(crate) fn spawn_trash_expiry(&self) {
        let app = self.clone();
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(EXPIRY_INTERVAL);
            loop {
                tokio::select! {
                    () = app.inner.events_closed.cancelled() => break,
                    _ = ticks.tick() => {
                        if let Err(err) = app.purge_expired_trash().await {
                            tracing::warn!(error = %err, "trash retention cleanup failed");
                        }
                    }
                }
            }
        });
    }

    /// Sets how many days media stay in the trash of a library.
    pub async fn set_trash_retention(&self, library: LibraryId, days: u32) -> AppResult<Library> {
        self.require_library(library).await?;
        if days == 0 || days > MAX_TRASH_RETENTION_DAYS {
            return Err(AppError::InvalidInput(format!(
                "trash retention must be 1 to {MAX_TRASH_RETENTION_DAYS} days"
            )));
        }
        self.inner.catalog.set_trash_retention(library, days).await?;
        self.inner
            .catalog
            .append_audit("library.trash_retention", &library.to_string(), json!({ "days": days }))
            .await?;
        self.publish_library(library);
        self.require_library(library).await
    }
}
