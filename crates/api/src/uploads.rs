//! Browser upload into a managed folder (IMP-01, ADR 0030): files are staged
//! one by one, then imported through the ordinary import (preview, copy).

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use futures_util::StreamExt;
use imgstow_application::AppError;
use imgstow_application::model::{Import, ImportLayout};
use imgstow_application::upload::{Upload, UploadedFile};
use imgstow_domain::{LibraryId, StorageRootId, UploadId};
use serde::Deserialize;
use utoipa::ToSchema;

use crate::ApiState;
use crate::error::{ApiError, ApiJson, ApiPath, ApiResult, ErrorBody};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateUpload {
    /// The managed folder the files will be imported into.
    pub target_root_id: StorageRootId,
}

/// Starts an upload into a managed folder. Files follow with
/// `PUT /uploads/{id}/files/{name}`, the import with `POST /uploads/{id}/import`.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/uploads", tag = "imports",
    params(("library_id" = LibraryId, Path)),
    request_body = CreateUpload,
    responses(
        (status = 201, body = Upload),
        (status = 400, body = ErrorBody, description = "The target is not a managed folder"),
        (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "Uploads are not available here"),
    ),
    security(("session" = [])))]
pub async fn create_upload(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<CreateUpload>,
) -> ApiResult<(StatusCode, Json<Upload>)> {
    let upload = state.app.create_upload(library, body.target_root_id).await?;
    Ok((StatusCode::CREATED, Json(upload)))
}

#[utoipa::path(get, path = "/api/v1/uploads/{upload_id}", tag = "imports",
    params(("upload_id" = UploadId, Path)),
    responses((status = 200, body = Upload), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_upload(State(state): State<ApiState>, ApiPath(id): ApiPath<UploadId>) -> ApiResult<Json<Upload>> {
    Ok(Json(state.app.get_upload(id).await?))
}

/// Stores one file of an upload; the body is the file's bytes. A name that is
/// taken gets a number (`IMG_0001 (2).JPG`); nothing is replaced.
#[utoipa::path(put, path = "/api/v1/uploads/{upload_id}/files/{name}", tag = "imports",
    params(("upload_id" = UploadId, Path), ("name" = String, Path, description = "File name, without folders")),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = 201, body = UploadedFile),
        (status = 400, body = ErrorBody, description = "Invalid name, empty or larger than announced"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Not enough free space, or the upload is being imported"),
        (status = 422, body = ErrorBody, description = "Not a photo or video format"),
    ),
    security(("session" = [])))]
pub async fn put_upload_file(
    State(state): State<ApiState>,
    ApiPath((id, name)): ApiPath<(UploadId, String)>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<(StatusCode, Json<UploadedFile>)> {
    let announced = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let mut writer = state.app.upload_file(id, &name, announced).await?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| ApiError::from(AppError::InvalidInput(format!("upload interrupted: {e}"))))?;
        writer.write(&chunk).await?;
    }
    let stored = writer.finish().await?;
    Ok((StatusCode::CREATED, Json(stored)))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportUpload {
    #[serde(default)]
    pub layout: ImportLayout,
}

/// Plans the import of the uploaded files (dry run with duplicates and
/// preview); the copy starts as for any import.
#[utoipa::path(post, path = "/api/v1/uploads/{upload_id}/import", tag = "imports",
    params(("upload_id" = UploadId, Path)),
    request_body = ImportUpload,
    responses(
        (status = 202, body = Import),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The managed folder is busy"),
        (status = 503, body = ErrorBody, description = "The managed folder is not reachable"),
    ),
    security(("session" = [])))]
pub async fn import_upload(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<UploadId>,
    ApiJson(body): ApiJson<ImportUpload>,
) -> ApiResult<(StatusCode, Json<Import>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(state.app.import_upload(id, body.layout).await?),
    ))
}

/// Removes an upload and its staged files (not while its import is open).
#[utoipa::path(delete, path = "/api/v1/uploads/{upload_id}", tag = "imports",
    params(("upload_id" = UploadId, Path)),
    responses(
        (status = 204),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Its import is still open"),
    ),
    security(("session" = [])))]
pub async fn discard_upload(State(state): State<ApiState>, ApiPath(id): ApiPath<UploadId>) -> ApiResult<StatusCode> {
    state.app.discard_upload(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
