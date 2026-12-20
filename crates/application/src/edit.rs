//! Edit previews (EDIT-01): renders a photo with a recipe applied, for the
//! editor's live view. Nothing is stored and the original is only read.

use crate::error::{AppError, AppResult};
use crate::service::App;
use imgstow_domain::{AssetId, EditRecipe, EditVariantId, JobId, MediaKind};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

/// Most variants per asset.
pub const MAX_VARIANTS: usize = 20;
/// Revisions kept per variant; older ones are dropped when a recipe is saved.
pub const MAX_REVISIONS: u32 = 200;
/// Most characters of a variant name.
pub const MAX_VARIANT_NAME_CHARS: usize = 80;

/// A named edit of an asset with its history (EDIT-01, CAT-06).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EditVariant {
    pub id: EditVariantId,
    pub asset_id: AssetId,
    pub name: String,
    /// The recipe in effect: the one of revision `head`, or the neutral recipe
    /// when `head` is 0.
    pub recipe: EditRecipe,
    /// Revision in effect; 0 means unedited.
    pub head: u32,
    /// Highest revision; redo is possible while `head < latest`.
    pub latest: u32,
    /// Lowest revision kept; undo is possible while `head >= oldest`
    /// (undo from `oldest` returns to the unedited picture only when it is 1).
    pub oldest: u32,
    /// True when the recipe in effect changes the picture.
    pub edited: bool,
    /// Concurrency token (CAT-06): send it back with every change.
    pub revision: u64,
    #[schema(value_type = String, format = DateTime)]
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[schema(value_type = String, format = DateTime)]
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

impl EditVariant {
    pub fn can_undo(&self) -> bool {
        self.head > 0 && (self.head > self.oldest || self.oldest == 1)
    }
    pub fn can_redo(&self) -> bool {
        self.head < self.latest
    }
}

/// One saved state in a variant's history.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EditRevision {
    pub number: u32,
    pub edited: bool,
    #[schema(value_type = String, format = DateTime)]
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Where undo and redo move the head of a variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditStep {
    Undo,
    Redo,
}

pub(crate) fn variant_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_VARIANT_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(AppError::InvalidInput(format!(
            "a variant name needs 1 to {MAX_VARIANT_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_owned())
}

fn checked(recipe: &EditRecipe) -> AppResult<()> {
    recipe.validate().map_err(|e| AppError::InvalidInput(e.to_string()))
}

/// Checks a recipe for a medium of `kind`: videos take trims, sound, quarter
/// turns and flips (VID-01.2) and a trim ends within the video
/// (`duration_ms`, when known); photos take no video edits.
fn checked_for(recipe: &EditRecipe, kind: MediaKind, duration_ms: Option<u64>) -> AppResult<()> {
    checked(recipe)?;
    if kind == MediaKind::Video {
        if !recipe.fits_video() {
            return Err(AppError::InvalidInput(
                "videos can be trimmed, muted, turned and flipped; other edits are for photos".into(),
            ));
        }
        if let Some(duration) = duration_ms {
            let v = &recipe.video;
            let end = v.trim_end_ms.unwrap_or(duration);
            if end > duration || v.trim_start_ms.saturating_add(imgstow_domain::MIN_CLIP_MS) > end {
                return Err(AppError::InvalidInput(format!(
                    "the trimmed clip must lie within the video ({duration} ms) and last at least {} ms",
                    imgstow_domain::MIN_CLIP_MS
                )));
            }
        }
    } else if !recipe.video.is_neutral() {
        return Err(AppError::InvalidInput("only videos can be trimmed or muted".into()));
    }
    Ok(())
}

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

impl App {
    /// The edit variants of an asset, oldest first.
    pub async fn edit_variants(&self, asset: AssetId) -> AppResult<Vec<EditVariant>> {
        self.require_asset(asset).await?;
        self.inner.catalog.edit_variants(asset).await
    }

    /// Creates a variant, optionally starting from a recipe (as its first
    /// revision), for example a copy of another variant.
    pub async fn create_edit_variant(
        &self,
        asset: AssetId,
        name: &str,
        recipe: Option<&EditRecipe>,
    ) -> AppResult<EditVariant> {
        let name = variant_name(name)?;
        let detail = self.get_asset(asset).await?;
        if let Some(recipe) = recipe {
            checked_for(recipe, detail.summary.kind, detail.summary.duration_ms)?;
        }
        let variant = self
            .inner
            .catalog
            .create_edit_variant(asset, &name, recipe, MAX_VARIANTS)
            .await?;
        self.edits_changed(asset).await;
        Ok(variant)
    }

    /// Saves a recipe as the next revision; revisions above the head (the
    /// redo branch) are dropped.
    pub async fn save_edit(
        &self,
        variant: EditVariantId,
        revision: u64,
        recipe: &EditRecipe,
    ) -> AppResult<EditVariant> {
        let current = self
            .inner
            .catalog
            .edit_variant(variant)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("edit variant {variant}")))?;
        let detail = self.get_asset(current.asset_id).await?;
        checked_for(recipe, detail.summary.kind, detail.summary.duration_ms)?;
        let variant = self
            .inner
            .catalog
            .save_edit(variant, revision, recipe, MAX_REVISIONS)
            .await?;
        self.edits_changed(variant.asset_id).await;
        Ok(variant)
    }

    /// Undo or redo: moves the head one revision.
    pub async fn step_edit(&self, variant: EditVariantId, revision: u64, step: EditStep) -> AppResult<EditVariant> {
        let variant = self.inner.catalog.step_edit(variant, revision, step).await?;
        self.edits_changed(variant.asset_id).await;
        Ok(variant)
    }

    pub async fn rename_edit_variant(
        &self,
        variant: EditVariantId,
        revision: u64,
        name: &str,
    ) -> AppResult<EditVariant> {
        let name = variant_name(name)?;
        self.inner.catalog.rename_edit_variant(variant, revision, &name).await
    }

    /// Deletes a variant and its history; the original is not affected.
    pub async fn delete_edit_variant(&self, variant: EditVariantId, revision: u64) -> AppResult<()> {
        let asset = self.inner.catalog.delete_edit_variant(variant, revision).await?;
        self.edits_changed(asset).await;
        Ok(())
    }

    /// The saved states of a variant, newest first.
    pub async fn edit_history(&self, variant: EditVariantId) -> AppResult<Vec<EditRevision>> {
        self.inner.catalog.edit_history(variant).await
    }

    async fn require_asset(&self, asset: AssetId) -> AppResult<()> {
        self.inner
            .catalog
            .get_asset(asset)
            .await?
            .map(|_| ())
            .ok_or_else(|| AppError::NotFound(format!("asset {asset}")))
    }

    /// Announces the change: views and smart albums with the "edited"
    /// criterion may show something else now.
    async fn edits_changed(&self, asset: AssetId) {
        if let Ok(Some(detail)) = self.inner.catalog.get_asset(asset).await {
            self.publish_assets(detail.library_id, vec![asset]);
        }
    }
}
