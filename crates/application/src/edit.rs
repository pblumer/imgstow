//! Edit previews (EDIT-01): renders a photo with a recipe applied, for the
//! editor's live view. Nothing is stored and the original is only read.

use crate::error::{AppError, AppResult};
use crate::service::App;
use imgstow_domain::{AssetId, EditRecipe, JobId, MediaKind};

/// Smallest and largest longer edge of an edit preview.
pub const EDIT_PREVIEW_EDGES: std::ops::RangeInclusive<u32> = 64..=crate::thumbnails::PREVIEW_EDGE;

impl App {
    /// JPEG bytes of the asset with `recipe` applied; the longer edge of the
    /// decoded picture is at most `max_edge` (before cropping).
    pub async fn edit_preview(&self, asset: AssetId, recipe: &EditRecipe, max_edge: u32) -> AppResult<Vec<u8>> {
        recipe.validate().map_err(|e| AppError::InvalidInput(e.to_string()))?;
        if !EDIT_PREVIEW_EDGES.contains(&max_edge) {
            return Err(AppError::InvalidInput(format!(
                "max_edge must be between {} and {}",
                EDIT_PREVIEW_EDGES.start(),
                EDIT_PREVIEW_EDGES.end()
            )));
        }
        let inner = &self.inner;
        let (root, relative, _, format) = inner
            .catalog
            .readable_location(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this asset".into()))?;
        if format.kind() == MediaKind::Video {
            return Err(AppError::Unsupported("videos cannot be edited yet".into()));
        }
        let source = inner.storage.local_file(&root, &relative).await?;
        let dir = inner.config.cache_dir.join("edit-previews");
        tokio::fs::create_dir_all(&dir).await.map_err(AppError::internal)?;
        let output = dir.join(format!("{}.jpg", JobId::new()));

        let permit = inner
            .thumbnail_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(AppError::internal)?;
        let rendered = inner
            .renderer
            .render_edit(&source, format, recipe, Some(max_edge), &output)
            .await;
        drop(permit);
        let bytes = match rendered {
            Ok(()) => tokio::fs::read(&output).await.map_err(AppError::internal),
            Err(e) => Err(e),
        };
        let _ = tokio::fs::remove_file(&output).await;
        bytes
    }
}
