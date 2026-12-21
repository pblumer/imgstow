//! Edit presets (EDIT-01, ADR 0037): named recipes that can be saved, shared as
//! JSON files and applied to many photos at once.
//!
//! A preset holds the look of an edit (light, colour, curves, detail) but never
//! its geometry: crops and rotations belong to one picture. Applying a preset
//! keeps each photo's geometry and saves the result as a new revision of the
//! photo's shown variant, so every photo can be undone on its own. Originals
//! are never touched.

use std::time::{Duration, Instant};

use imgstow_domain::{
    AssetId, EditPresetId, EditRecipe, JobId, JobStatus, LibraryId, MediaKind, RECIPE_VERSION, edit::Geometry,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

use crate::edit::{EditVariant, MAX_REVISIONS, MAX_VARIANTS};
use crate::error::{AppError, AppResult};
use crate::model::{IssueSeverity, Job, JobKind, JobProgress};
use crate::service::{App, MAX_BATCH_ITEMS};

/// Most presets in a catalog.
pub const MAX_PRESETS: usize = 500;
/// Most characters of a preset name.
pub const MAX_PRESET_NAME_CHARS: usize = 80;
/// The `format` value of a preset file.
pub const PRESET_FILE_FORMAT: &str = "imgstow.edit-preset";
/// The preset file version this build writes and understands.
pub const PRESET_FILE_VERSION: u32 = 1;

/// A named look that can be applied to many photos (EDIT-01).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EditPreset {
    pub id: EditPresetId,
    pub name: String,
    /// The look; its geometry is always neutral.
    pub recipe: EditRecipe,
    /// Concurrency token (CAT-06): send it back with every change.
    pub revision: u64,
    #[schema(value_type = String, format = DateTime)]
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[schema(value_type = String, format = DateTime)]
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// A preset as a portable JSON file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PresetFile {
    /// Always `imgstow.edit-preset`.
    pub format: String,
    /// File version; see [`PRESET_FILE_VERSION`].
    pub version: u32,
    pub name: String,
    pub recipe: EditRecipe,
}

/// A change of a preset: a new name, a new look, or both.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PresetUpdate {
    pub revision: u64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub recipe: Option<EditRecipe>,
}

/// Photos to apply a preset to.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyPresetRequest {
    pub assets: Vec<AssetId>,
    /// Name of the variant created for photos that have none yet.
    pub variant_name: String,
}

fn preset_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_PRESET_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(AppError::InvalidInput(format!(
            "a preset name needs 1 to {MAX_PRESET_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_owned())
}

/// The look of a recipe: the same recipe with neutral geometry.
pub fn look(recipe: &EditRecipe) -> EditRecipe {
    EditRecipe {
        geometry: Geometry::default(),
        ..recipe.clone()
    }
}

/// `current` with the look of `preset`: geometry stays, everything else is
/// replaced.
pub fn with_look(current: &EditRecipe, preset: &EditRecipe) -> EditRecipe {
    EditRecipe {
        version: RECIPE_VERSION,
        geometry: current.geometry.clone(),
        ..preset.clone()
    }
}

fn checked_look(recipe: &EditRecipe) -> AppResult<EditRecipe> {
    recipe.validate().map_err(|e| AppError::InvalidInput(e.to_string()))?;
    Ok(look(recipe))
}

/// `name`, or `name 2`, `name 3` … when it is taken (case ignored).
fn free_name(name: &str, taken: &[String]) -> String {
    let used = |candidate: &str| taken.iter().any(|t| t.to_lowercase() == candidate.to_lowercase());
    if !used(name) {
        return name.to_owned();
    }
    (2..)
        .map(|n| {
            let suffix = format!(" {n}");
            let keep = MAX_PRESET_NAME_CHARS - suffix.chars().count();
            let stem: String = name.chars().take(keep).collect();
            format!("{}{suffix}", stem.trim_end())
        })
        .find(|candidate| !used(candidate))
        .unwrap_or_else(|| name.to_owned())
}

/// The variant a photo shows (ADR 0036): the most recently changed one.
fn shown(variants: &[EditVariant]) -> Option<&EditVariant> {
    variants.iter().max_by(|a, b| {
        a.updated_at
            .cmp(&b.updated_at)
            .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
    })
}

impl App {
    /// All presets, sorted by name.
    pub async fn edit_presets(&self) -> AppResult<Vec<EditPreset>> {
        self.inner.catalog.edit_presets().await
    }

    pub async fn edit_preset(&self, id: EditPresetId) -> AppResult<EditPreset> {
        self.inner
            .catalog
            .edit_preset(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("edit preset {id}")))
    }

    /// Saves the look of `recipe` (its geometry is dropped) as a new preset.
    pub async fn create_edit_preset(&self, name: &str, recipe: &EditRecipe) -> AppResult<EditPreset> {
        let name = preset_name(name)?;
        let recipe = checked_look(recipe)?;
        self.inner.catalog.create_edit_preset(&name, &recipe, MAX_PRESETS).await
    }

    /// Renames a preset or replaces its look.
    pub async fn update_edit_preset(&self, id: EditPresetId, update: &PresetUpdate) -> AppResult<EditPreset> {
        let name = update.name.as_deref().map(preset_name).transpose()?;
        let recipe = update.recipe.as_ref().map(checked_look).transpose()?;
        self.inner
            .catalog
            .update_edit_preset(id, update.revision, name.as_deref(), recipe.as_ref())
            .await
    }

    /// Deletes a preset; photos it was applied to keep their edits.
    pub async fn delete_edit_preset(&self, id: EditPresetId, revision: u64) -> AppResult<()> {
        self.inner.catalog.delete_edit_preset(id, revision).await
    }

    /// A preset as a file to share.
    pub async fn export_edit_preset(&self, id: EditPresetId) -> AppResult<PresetFile> {
        let preset = self.edit_preset(id).await?;
        Ok(PresetFile {
            format: PRESET_FILE_FORMAT.into(),
            version: PRESET_FILE_VERSION,
            name: preset.name,
            recipe: preset.recipe,
        })
    }

    /// Adds a preset from a file; a taken name gets a number.
    pub async fn import_edit_preset(&self, file: &PresetFile) -> AppResult<EditPreset> {
        if file.format != PRESET_FILE_FORMAT {
            return Err(AppError::InvalidInput("this is not an imgstow preset file".into()));
        }
        if file.version == 0 || file.version > PRESET_FILE_VERSION || file.recipe.version > RECIPE_VERSION {
            return Err(AppError::InvalidInput(
                "this preset was made by a newer imgstow and cannot be read".into(),
            ));
        }
        let name = preset_name(&file.name)?;
        let recipe = checked_look(&file.recipe)?;
        let taken: Vec<String> = self
            .inner
            .catalog
            .edit_presets()
            .await?
            .into_iter()
            .map(|p| p.name)
            .collect();
        let name = free_name(&name, &taken);
        self.inner.catalog.create_edit_preset(&name, &recipe, MAX_PRESETS).await
    }

    /// Applies a preset to photos of a library as a job: each photo gets a new
    /// revision of its shown variant (or a new variant), its geometry stays.
    pub async fn apply_edit_preset(
        &self,
        library: LibraryId,
        preset: EditPresetId,
        request: ApplyPresetRequest,
    ) -> AppResult<Job> {
        if request.assets.is_empty() || request.assets.len() > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "a preset applies to 1 to {MAX_BATCH_ITEMS} photos at a time"
            )));
        }
        let variant_name = crate::edit::variant_name(&request.variant_name)?;
        self.require_library(library).await?;
        self.require_own(library, &request.assets, &[]).await?;
        // The look at the start counts, even if the preset changes meanwhile.
        let preset = self.edit_preset(preset).await?;
        let now = OffsetDateTime::now_utc();
        let job = Job {
            id: JobId::new(),
            kind: JobKind::ApplyPreset,
            library_id: library,
            storage_root_id: None,
            status: JobStatus::Running,
            discovered: request.assets.len() as u64,
            processed: 0,
            added: 0,
            updated: 0,
            unchanged: 0,
            missing: 0,
            error_count: 0,
            warning_count: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        self.inner.catalog.create_job(&job).await?;
        self.inner
            .catalog
            .append_audit(
                "edit_preset.apply",
                &preset.id.to_string(),
                json!({
                    "library": library.to_string(),
                    "job": job.id.to_string(),
                    "preset": preset.name,
                    "photos": request.assets.len(),
                }),
            )
            .await?;
        self.publish_job(job.id).await;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let started = job.clone();
        tokio::spawn(async move {
            let mut progress = JobProgress {
                discovered: request.assets.len() as u64,
                ..JobProgress::default()
            };
            let outcome = app
                .apply_look(
                    &started,
                    &preset,
                    &request.assets,
                    &variant_name,
                    &mut progress,
                    &cancel,
                )
                .await;
            let (status, message) = match outcome {
                Ok(()) if cancel.is_cancelled() => (JobStatus::Cancelled, None),
                Ok(()) if progress.warning_count > 0 => (JobStatus::CompletedWithErrors, None),
                Ok(()) => (JobStatus::Succeeded, None),
                Err(err) => (JobStatus::Failed, Some(format!("applying the preset failed: {err}"))),
            };
            let _ = app
                .inner
                .catalog
                .finish_job(started.id, status, &progress, message.as_deref())
                .await;
            app.unregister_job(started.id);
            app.publish_job(started.id).await;
        });
        Ok(job)
    }

    async fn apply_look(
        &self,
        job: &Job,
        preset: &EditPreset,
        assets: &[AssetId],
        variant_name: &str,
        progress: &mut JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let mut reported = Instant::now();
        let mut changed = Vec::new();
        for &asset in assets {
            if cancel.is_cancelled() {
                break;
            }
            match self
                .apply_look_to(job.library_id, asset, &preset.recipe, variant_name)
                .await?
            {
                Ok(true) => {
                    progress.updated += 1;
                    changed.push(asset);
                }
                Ok(false) => progress.unchanged += 1,
                Err(reason) => {
                    progress.warning_count += 1;
                    self.inner
                        .catalog
                        .add_job_issue(job.id, IssueSeverity::Warning, &asset.to_string(), &reason)
                        .await?;
                }
            }
            progress.processed += 1;
            if reported.elapsed() >= Duration::from_millis(500) {
                reported = Instant::now();
                self.inner.catalog.update_job_progress(job.id, progress).await?;
                self.publish_job(job.id).await;
                self.publish_assets(job.library_id, std::mem::take(&mut changed));
            }
        }
        if !changed.is_empty() {
            self.publish_assets(job.library_id, changed);
        }
        Ok(())
    }

    /// `Ok(Ok(true))` when the photo changed, `Ok(Ok(false))` when it already
    /// had the look, `Ok(Err(reason))` when it was skipped.
    async fn apply_look_to(
        &self,
        library: LibraryId,
        asset: AssetId,
        look: &EditRecipe,
        variant_name: &str,
    ) -> AppResult<Result<bool, String>> {
        let detail = match self.inner.catalog.get_asset(asset).await? {
            Some(detail) if detail.library_id == library => detail,
            _ => return Ok(Err("not a medium of this library".into())),
        };
        let name = &detail.summary.file_name;
        if detail.summary.kind == MediaKind::Video {
            return Ok(Err(format!("'{name}' is a video; presets apply to photos")));
        }
        // A concurrent change (the editor saving) is answered by a retry.
        for _ in 0..3 {
            let variants = self.inner.catalog.edit_variants(asset).await?;
            let result = match shown(&variants) {
                None => {
                    if look.is_identity() {
                        return Ok(Ok(false));
                    }
                    self.inner
                        .catalog
                        .create_edit_variant(asset, variant_name, Some(look), MAX_VARIANTS)
                        .await
                        .map(|_| ())
                }
                Some(variant) => {
                    let next = with_look(&variant.recipe, look);
                    if next == variant.recipe {
                        return Ok(Ok(false));
                    }
                    self.inner
                        .catalog
                        .save_edit(variant.id, variant.revision, &next, MAX_REVISIONS)
                        .await
                        .map(|_| ())
                }
            };
            match result {
                Ok(()) => return Ok(Ok(true)),
                Err(AppError::Conflict(_)) => continue,
                Err(AppError::NotFound(_)) => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(Err(format!("'{name}' was being edited elsewhere; try again")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use imgstow_domain::edit::CropRect;

    #[test]
    fn a_look_drops_geometry_and_keeps_the_photos_own() {
        let mut preset = EditRecipe::default();
        preset.light.exposure = 1.0;
        preset.color.black_and_white = true;
        preset.geometry.quarter_turns = 1;
        let preset = look(&preset);
        assert_eq!(preset.geometry, Geometry::default());

        let mut photo = EditRecipe::default();
        photo.geometry.crop = Some(CropRect {
            x: 0.1,
            y: 0.1,
            width: 0.5,
            height: 0.5,
        });
        photo.light.contrast = 30.0;
        let applied = with_look(&photo, &preset);
        assert_eq!(applied.geometry, photo.geometry);
        assert_eq!(applied.light.exposure, 1.0);
        assert_eq!(applied.light.contrast, 0.0, "the preset's look replaces the photo's");
        assert!(applied.color.black_and_white);
    }

    #[test]
    fn taken_names_get_a_number() {
        let taken = vec!["Warm".to_owned(), "warm 2".to_owned()];
        assert_eq!(free_name("Cool", &taken), "Cool");
        assert_eq!(free_name("WARM", &taken), "WARM 3");
        let long = "x".repeat(MAX_PRESET_NAME_CHARS);
        let named = free_name(&long, std::slice::from_ref(&long));
        assert_eq!(named.chars().count(), MAX_PRESET_NAME_CHARS);
        assert!(named.ends_with(" 2"));
    }

    #[test]
    fn preset_files_are_strict() {
        let file: PresetFile = serde_json::from_str(
            r#"{"format":"imgstow.edit-preset","version":1,"name":"Warm","recipe":{"version":1,"color":{"temperature":20}}}"#,
        )
        .unwrap();
        assert_eq!(file.recipe.color.temperature, 20.0);
        assert!(
            serde_json::from_str::<PresetFile>(
                r#"{"format":"x","version":1,"name":"a","recipe":{"version":1},"extra":1}"#
            )
            .is_err()
        );
    }
}
