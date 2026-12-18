//! Trash (LIB-03.6). Media in the trash are hidden from every view and can be
//! restored. After the library's retention period, or on request, they are
//! removed from the catalog. Their files are never touched (all storage roots
//! are referenced read-only folders); scans leave such files out while they
//! stay unchanged.

use crate::error::{AppError, AppResult};
use crate::model::{Library, TrashResult};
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
        Ok(TrashResult { changed })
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
        Ok(TrashResult { changed })
    }

    /// Removes media in the trash from the catalog for good. Media outside the
    /// trash are left alone, so nothing can be removed without passing the trash.
    pub async fn purge_assets(&self, library: LibraryId, ids: Vec<AssetId>) -> AppResult<TrashResult> {
        self.require_library(library).await?;
        Self::check_items(&ids)?;
        let changed = self.inner.catalog.purge_trashed(library, &ids).await?;
        self.after_purge(library, changed, "request", ids).await?;
        Ok(TrashResult { changed })
    }

    /// Removes every medium in the trash from the catalog.
    pub async fn empty_trash(&self, library: LibraryId) -> AppResult<TrashResult> {
        self.require_library(library).await?;
        let changed = self.purge_where(library, None, "empty").await?;
        Ok(TrashResult { changed })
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
        self.require_library(library).await
    }
}
