//! Regenerable thumbnail cache. Derivatives are keyed by library, content hash
//! and size; they never replace or touch the original.

use crate::error::{AppError, AppResult};
use crate::model::{DerivativeRecord, DerivativeStatus};
use crate::service::App;
use imgstow_domain::{AssetId, LibraryId};
use std::path::PathBuf;
use tokio::sync::OwnedSemaphorePermit;

/// Longer edge of grid thumbnails in pixels.
pub const THUMBNAIL_EDGE: u32 = 320;

impl App {
    fn thumbnail_path(&self, library: LibraryId, sha256: &str, edge: u32) -> PathBuf {
        let shard = &sha256[..2.min(sha256.len())];
        self.inner
            .config
            .cache_dir
            .join(library.to_string())
            .join("thumbnails")
            .join(shard)
            .join(format!("{sha256}-{edge}.jpg"))
    }

    /// Returns the path of a cached thumbnail, rendering it on demand.
    pub async fn thumbnail(&self, asset: AssetId) -> AppResult<PathBuf> {
        let permit = self
            .inner
            .thumbnail_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(AppError::internal)?;
        self.render_thumbnail_with_permit(asset, THUMBNAIL_EDGE, permit).await
    }

    pub(crate) async fn render_thumbnail_with_permit(
        &self,
        asset: AssetId,
        edge: u32,
        permit: OwnedSemaphorePermit,
    ) -> AppResult<PathBuf> {
        let inner = &self.inner;
        let (root, relative, sha256, format) = inner
            .catalog
            .readable_location(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this asset".into()))?;
        if sha256.len() < 2 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::internal("catalog contains an invalid content hash"));
        }
        let output = self.thumbnail_path(root.library_id, &sha256, edge);
        if tokio::fs::try_exists(&output).await.unwrap_or(false) {
            return Ok(output);
        }

        let variant = format!("thumb-{edge}");
        let generator = inner.renderer.generator();
        if let Some(existing) = inner.catalog.get_derivative(root.library_id, &sha256, &variant).await?
            && existing.status == DerivativeStatus::Failed
            && existing.generator == generator
        {
            return Err(AppError::Unsupported(
                existing
                    .error
                    .unwrap_or_else(|| "thumbnail could not be generated".into()),
            ));
        }

        let source = inner.storage.local_file(&root, &relative).await?;
        let parent = output
            .parent()
            .ok_or_else(|| AppError::internal("invalid cache path"))?;
        tokio::fs::create_dir_all(parent).await.map_err(AppError::internal)?;
        let temp = parent.join(format!(".{}.{}.tmp.jpg", sha256, imgstow_domain::JobId::new()));

        let result = inner.renderer.render(&source, format, edge, &temp).await;
        drop(permit);
        match result {
            Ok(()) => {
                tokio::fs::rename(&temp, &output).await.map_err(AppError::internal)?;
                inner
                    .catalog
                    .put_derivative(
                        root.library_id,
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
                            root.library_id,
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
