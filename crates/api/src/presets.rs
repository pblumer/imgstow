//! Edit presets (EDIT-01, ADR 0037): save, share as JSON files and apply to
//! many photos. Every change names the revision it is based on.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use imgstow_application::model::Job;
use imgstow_application::preset::{ApplyPresetRequest, EditPreset, PresetFile, PresetUpdate};
use imgstow_domain::{EditPresetId, EditRecipe, LibraryId};
use serde::Deserialize;
use utoipa::ToSchema;

use crate::ApiState;
use crate::error::{ApiJson, ApiPath, ApiQuery, ApiResult, ErrorBody};
use crate::routes::RevisionQuery;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateEditPreset {
    pub name: String,
    /// The look to save; its geometry (crop, rotation) is dropped.
    pub recipe: EditRecipe,
}

/// All presets, sorted by name.
#[utoipa::path(get, path = "/api/v1/edit-presets", tag = "edits",
    responses((status = 200, body = [EditPreset])),
    security(("session" = [])))]
pub async fn list_presets(State(state): State<ApiState>) -> ApiResult<Json<Vec<EditPreset>>> {
    Ok(Json(state.app.edit_presets().await?))
}

/// Saves a look as a preset; crop and rotation are not part of it.
#[utoipa::path(post, path = "/api/v1/edit-presets", tag = "edits",
    request_body = CreateEditPreset,
    responses(
        (status = 201, body = EditPreset),
        (status = 400, body = ErrorBody, description = "Invalid name or recipe"),
        (status = 409, body = ErrorBody, description = "Name taken or too many presets"),
    ),
    security(("session" = [])))]
pub async fn create_preset(
    State(state): State<ApiState>,
    ApiJson(body): ApiJson<CreateEditPreset>,
) -> ApiResult<(StatusCode, Json<EditPreset>)> {
    let preset = state.app.create_edit_preset(&body.name, &body.recipe).await?;
    Ok((StatusCode::CREATED, Json(preset)))
}

/// Renames a preset or replaces its look.
#[utoipa::path(patch, path = "/api/v1/edit-presets/{preset_id}", tag = "edits",
    params(("preset_id" = EditPresetId, Path)),
    request_body = PresetUpdate,
    responses(
        (status = 200, body = EditPreset),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Name taken or changed elsewhere"),
    ),
    security(("session" = [])))]
pub async fn update_preset(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<EditPresetId>,
    ApiJson(body): ApiJson<PresetUpdate>,
) -> ApiResult<Json<EditPreset>> {
    Ok(Json(state.app.update_edit_preset(id, &body).await?))
}

/// Deletes a preset; photos it was applied to keep their edits.
#[utoipa::path(delete, path = "/api/v1/edit-presets/{preset_id}", tag = "edits",
    params(("preset_id" = EditPresetId, Path), RevisionQuery),
    responses(
        (status = 204, description = "Deleted"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere in the meantime"),
    ),
    security(("session" = [])))]
pub async fn delete_preset(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<EditPresetId>,
    ApiQuery(query): ApiQuery<RevisionQuery>,
) -> ApiResult<StatusCode> {
    state.app.delete_edit_preset(id, query.revision).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A preset as a JSON file to share (download).
#[utoipa::path(get, path = "/api/v1/edit-presets/{preset_id}/file", tag = "edits",
    params(("preset_id" = EditPresetId, Path)),
    responses((status = 200, body = PresetFile), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn export_preset(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<EditPresetId>,
) -> ApiResult<impl IntoResponse> {
    let file = state.app.export_edit_preset(id).await?;
    let stem: String = file
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "preset" } else { stem };
    let disposition = format!("attachment; filename=\"{stem}.imgstow-preset.json\"");
    Ok(([(header::CONTENT_DISPOSITION, disposition)], Json(file)))
}

/// Adds a preset from a preset file; a taken name gets a number.
#[utoipa::path(post, path = "/api/v1/edit-presets/import", tag = "edits",
    request_body = PresetFile,
    responses(
        (status = 201, body = EditPreset),
        (status = 400, body = ErrorBody, description = "Not a preset file, or made by a newer version"),
        (status = 409, body = ErrorBody, description = "Too many presets"),
    ),
    security(("session" = [])))]
pub async fn import_preset(
    State(state): State<ApiState>,
    ApiJson(file): ApiJson<PresetFile>,
) -> ApiResult<(StatusCode, Json<EditPreset>)> {
    Ok((StatusCode::CREATED, Json(state.app.import_edit_preset(&file).await?)))
}

/// Applies a preset to photos of a library as a job. Each photo keeps its
/// crop and rotation and gets a new revision it can undo; videos are skipped.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/edit-presets/{preset_id}/apply", tag = "edits",
    params(("library_id" = LibraryId, Path), ("preset_id" = EditPresetId, Path)),
    request_body = ApplyPresetRequest,
    responses(
        (status = 202, body = Job),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn apply_preset(
    State(state): State<ApiState>,
    ApiPath((library, id)): ApiPath<(LibraryId, EditPresetId)>,
    ApiJson(body): ApiJson<ApplyPresetRequest>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let job = state.app.apply_edit_preset(library, id, body).await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}
