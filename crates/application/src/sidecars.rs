//! XMP sidecars next to files in managed folders (LIB-04.2/04.3, ADR 0038).
//!
//! After every change of a medium's marks (rating, favourite, flag, tags) and
//! after every scan, files in managed folders whose sidecar is due get the
//! marks merged into `<name>.xmp` (or the sidecar already read with them).
//! Referenced folders are never written: there the catalog and exports keep
//! the marks. A sidecar that cannot be changed safely is left as it is and the
//! reason is shown with the file.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use imgstow_domain::{AssetId, RelativeMediaPath, StorageRootId};

use crate::model::{PendingSidecar, StorageRoot};
use crate::ports::{MAX_SIDECAR_BYTES, SidecarMarks};
use crate::service::App;
use crate::{AppError, AppResult};

/// Files handled per catalog query.
const BATCH: u32 = 200;

/// What a sync did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SidecarSyncReport {
    /// Sidecars created or changed.
    pub written: u64,
    /// Files whose sidecar already had the marks or that need none.
    pub unchanged: u64,
    /// Sidecars left as they were (see the file's sidecar state).
    pub failed: u64,
}

impl App {
    /// Asks for a sync in the background; requests while one runs are folded
    /// into one more run.
    pub(crate) fn request_sidecar_sync(&self) {
        self.inner.sidecar_wanted.store(true, Ordering::SeqCst);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let app = self.clone();
        handle.spawn(async move {
            loop {
                let Ok(guard) = app.inner.sidecar_lock.try_lock() else {
                    return; // the running sync sees the request
                };
                while app.inner.sidecar_wanted.swap(false, Ordering::SeqCst) {
                    if let Err(err) = app.sync_sidecars_locked(None).await {
                        tracing::warn!(error = %err, "writing XMP sidecars failed");
                    }
                }
                drop(guard);
                if !app.inner.sidecar_wanted.load(Ordering::SeqCst) {
                    return;
                }
            }
        });
    }

    /// Writes every due sidecar (of `assets`, or of all media) now.
    pub async fn sync_sidecars(&self, assets: Option<Vec<AssetId>>) -> AppResult<SidecarSyncReport> {
        let _guard = self.inner.sidecar_lock.lock().await;
        self.sync_sidecars_locked(assets).await
    }

    async fn sync_sidecars_locked(&self, assets: Option<Vec<AssetId>>) -> AppResult<SidecarSyncReport> {
        let mut report = SidecarSyncReport::default();
        let mut roots: HashMap<StorageRootId, Option<StorageRoot>> = HashMap::new();
        // Every round marks what it handled, so the next query moves on; a
        // round that handles nothing ends the loop.
        loop {
            let due = self.inner.catalog.pending_sidecars(assets.as_deref(), BATCH).await?;
            if due.is_empty() {
                break;
            }
            let mut progressed = false;
            for item in due {
                let root = match roots.get(&item.root) {
                    Some(root) => root.clone(),
                    None => {
                        let root = self.inner.catalog.get_storage_root(item.root).await?;
                        roots.insert(item.root, root.clone());
                        root
                    }
                };
                let Some(root) = root else { continue };
                match self.sync_one(&root, &item).await {
                    Ok(Some(true)) => report.written += 1,
                    Ok(Some(false)) => report.unchanged += 1,
                    Ok(None) => continue,
                    Err(_) => report.failed += 1,
                }
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
        Ok(report)
    }

    /// `Some(true)` written, `Some(false)` nothing to change, `None` skipped
    /// for now (the medium is gone or the folder went offline). Errors are
    /// recorded with the location.
    async fn sync_one(&self, root: &StorageRoot, item: &PendingSidecar) -> AppResult<Option<bool>> {
        let Some(detail) = self.inner.catalog.get_asset(item.asset).await? else {
            return Ok(None);
        };
        let revision = detail.summary.revision;
        let marks = SidecarMarks {
            rating: detail.summary.rating,
            favorite: detail.summary.favorite,
            flag: detail.summary.flag.as_str().to_owned(),
            tags: detail.tags.clone(),
        };
        let outcome = self.write_marks(root, item, &marks).await;
        match outcome {
            Ok(written) => {
                // The scan notices the new sidecar and reads it like any other.
                self.inner.catalog.finish_sidecar(item.location, revision, None).await?;
                Ok(Some(written.is_some()))
            }
            Err(AppError::Unavailable(_)) if self.inner.storage.check_available(root).await.is_err() => Ok(None),
            Err(err) => {
                let message = err.to_string();
                tracing::warn!(path = item.path.as_str(), error = %message, "XMP sidecar left unchanged");
                self.inner
                    .catalog
                    .finish_sidecar(item.location, revision, Some(&message))
                    .await?;
                Err(err)
            }
        }
    }

    /// Merges and writes; `None` when the sidecar already has the marks or no
    /// sidecar is needed.
    async fn write_marks(
        &self,
        root: &StorageRoot,
        item: &PendingSidecar,
        marks: &SidecarMarks,
    ) -> AppResult<Option<crate::model::SidecarFile>> {
        // The sidecar read with the file, else one that appeared since the last
        // scan (`<name>.xmp`, then `<stem>.xmp`, as the scan looks for them),
        // else a new `<name>.xmp`. An existing one is never replaced unmerged.
        let name = format!("{}.xmp", item.path.as_str());
        let stem = item
            .path
            .as_str()
            .rsplit_once('.')
            .filter(|(stem, _)| !stem.ends_with('/') && !stem.is_empty())
            .map(|(stem, _)| format!("{stem}.xmp"));
        let mut candidates: Vec<String> = item.sidecar.iter().map(|s| s.path.as_str().to_owned()).collect();
        candidates.push(name.clone());
        candidates.extend(stem);
        let mut found = None;
        for candidate in candidates {
            let Ok(path) = RelativeMediaPath::new(candidate) else {
                continue;
            };
            match self.inner.storage.read_sidecar(root, &path, MAX_SIDECAR_BYTES).await {
                Ok(bytes) => {
                    found = Some((path, bytes));
                    break;
                }
                Err(AppError::NotFound(_)) => continue,
                Err(err) => return Err(err),
            }
        }
        let (target, existing) = match found {
            Some((path, bytes)) => (path, Some(bytes)),
            None if marks.is_empty() => return Ok(None),
            None => (
                RelativeMediaPath::new(name)
                    .map_err(|e| AppError::InvalidInput(format!("no sidecar name for this file: {e}")))?,
                None,
            ),
        };
        let merged = self.inner.metadata.merge_sidecar(existing.as_deref(), marks)?;
        if existing.as_deref() == Some(merged.as_slice()) {
            return Ok(None);
        }
        self.inner.storage.write_sidecar(root, &target, merged).await.map(Some)
    }
}
