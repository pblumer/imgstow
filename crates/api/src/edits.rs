//! Edit variants and their history (EDIT-01, CAT-06, ADR 0034). Every change
//! names the revision it is based on; a stale one answers 409.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use imgstow_application::edit::{EditRevision, EditStep, EditVariant};
use imgstow_domain::{AssetId, EditRecipe, EditVariantId};
use serde::Deserialize;
use utoipa::ToSchema;

use crate::ApiState;
use crate::error::{ApiJson, ApiPath, ApiQuery, ApiResult, ErrorBody};
use crate::routes::RevisionQuery;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateEditVariant {
    pub name: String,
    /// The first revision, for example a copy of another variant's recipe.
    #[serde(default)]
    pub recipe: Option<EditRecipe>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveEdit {
    pub revision: u64,
    pub recipe: EditRecipe,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StepEdit {
    pub revision: u64,
    pub step: EditStep,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameEditVariant {
    pub revision: u64,
    pub name: String,
}

/// The edit variants of a medium, oldest first.
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/edits", tag = "edits",
    params(("asset_id" = AssetId, Path)),
    responses((status = 200, body = [EditVariant]), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_edits(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
) -> ApiResult<Json<Vec<EditVariant>>> {
    Ok(Json(state.app.edit_variants(asset).await?))
}

/// Creates an edit variant; the original stays unchanged.
#[utoipa::path(post, path = "/api/v1/assets/{asset_id}/edits", tag = "edits",
    params(("asset_id" = AssetId, Path)),
    request_body = CreateEditVariant,
    responses(
        (status = 201, body = EditVariant),
        (status = 400, body = ErrorBody, description = "Invalid name or recipe"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Name taken or too many variants"),
    ),
    security(("session" = [])))]
pub async fn create_edit(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    ApiJson(body): ApiJson<CreateEditVariant>,
) -> ApiResult<(StatusCode, Json<EditVariant>)> {
    let variant = state
        .app
        .create_edit_variant(asset, &body.name, body.recipe.as_ref())
        .await?;
    Ok((StatusCode::CREATED, Json(variant)))
}

/// Saves a recipe as the next revision (the redo branch is dropped).
#[utoipa::path(put, path = "/api/v1/edits/{variant_id}/recipe", tag = "edits",
    params(("variant_id" = EditVariantId, Path)),
    request_body = SaveEdit,
    responses(
        (status = 200, body = EditVariant),
        (status = 400, body = ErrorBody, description = "Invalid recipe"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere in the meantime"),
    ),
    security(("session" = [])))]
pub async fn save_edit(
    State(state): State<ApiState>,
    ApiPath(variant): ApiPath<EditVariantId>,
    ApiJson(body): ApiJson<SaveEdit>,
) -> ApiResult<Json<EditVariant>> {
    Ok(Json(state.app.save_edit(variant, body.revision, &body.recipe).await?))
}

/// Undo or redo one revision.
#[utoipa::path(post, path = "/api/v1/edits/{variant_id}/steps", tag = "edits",
    params(("variant_id" = EditVariantId, Path)),
    request_body = StepEdit,
    responses(
        (status = 200, body = EditVariant),
        (status = 400, body = ErrorBody, description = "Nothing to undo or redo"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere in the meantime"),
    ),
    security(("session" = [])))]
pub async fn step_edit(
    State(state): State<ApiState>,
    ApiPath(variant): ApiPath<EditVariantId>,
    ApiJson(body): ApiJson<StepEdit>,
) -> ApiResult<Json<EditVariant>> {
    Ok(Json(state.app.step_edit(variant, body.revision, body.step).await?))
}

/// Renames an edit variant.
#[utoipa::path(patch, path = "/api/v1/edits/{variant_id}", tag = "edits",
    params(("variant_id" = EditVariantId, Path)),
    request_body = RenameEditVariant,
    responses(
        (status = 200, body = EditVariant),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Name taken or changed elsewhere"),
    ),
    security(("session" = [])))]
pub async fn rename_edit(
    State(state): State<ApiState>,
    ApiPath(variant): ApiPath<EditVariantId>,
    ApiJson(body): ApiJson<RenameEditVariant>,
) -> ApiResult<Json<EditVariant>> {
    Ok(Json(
        state
            .app
            .rename_edit_variant(variant, body.revision, &body.name)
            .await?,
    ))
}

/// Deletes an edit variant and its history; the original is not affected.
#[utoipa::path(delete, path = "/api/v1/edits/{variant_id}", tag = "edits",
    params(("variant_id" = EditVariantId, Path), RevisionQuery),
    responses(
        (status = 204, description = "Deleted"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere in the meantime"),
    ),
    security(("session" = [])))]
pub async fn delete_edit(
    State(state): State<ApiState>,
    ApiPath(variant): ApiPath<EditVariantId>,
    ApiQuery(query): ApiQuery<RevisionQuery>,
) -> ApiResult<StatusCode> {
    state.app.delete_edit_variant(variant, query.revision).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The saved states of a variant, newest first.
#[utoipa::path(get, path = "/api/v1/edits/{variant_id}/history", tag = "edits",
    params(("variant_id" = EditVariantId, Path)),
    responses((status = 200, body = [EditRevision]), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn edit_history(
    State(state): State<ApiState>,
    ApiPath(variant): ApiPath<EditVariantId>,
) -> ApiResult<Json<Vec<EditRevision>>> {
    Ok(Json(state.app.edit_history(variant).await?))
}
