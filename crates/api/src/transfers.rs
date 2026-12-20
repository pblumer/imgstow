//! Transfers to other storage (STO-03, ADR 0049): plan, start, discard.

use crate::ApiState;
use crate::error::{ApiJson, ApiPath, ApiResult, ErrorBody};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use imgstow_application::transfer::{Transfer, TransferRequest};
use imgstow_domain::{LibraryId, TransferId};

/// Recent transfers of a library, newest first (discarded ones are left out).
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/transfers", tag = "transfers",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<Transfer>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_transfers(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<Transfer>>> {
    Ok(Json(state.app.list_transfers(library).await?))
}

/// Plans copying or moving media to a managed folder or managed S3 storage.
/// Nothing is copied yet; the summary says how many media and bytes, and how
/// many are on the target already or have no readable copy.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/transfers", tag = "transfers",
    params(("library_id" = LibraryId, Path)),
    request_body = TransferRequest,
    responses(
        (status = 201, body = Transfer),
        (status = 400, body = ErrorBody, description = "No selection, or the target is not managed storage"),
        (status = 404, body = ErrorBody),
        (status = 503, body = ErrorBody, description = "The target is not reachable"),
    ),
    security(("session" = [])))]
pub async fn create_transfer(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<TransferRequest>,
) -> ApiResult<(StatusCode, Json<Transfer>)> {
    Ok((
        StatusCode::CREATED,
        Json(state.app.create_transfer(library, request).await?),
    ))
}

#[utoipa::path(get, path = "/api/v1/transfers/{transfer_id}", tag = "transfers",
    params(("transfer_id" = TransferId, Path)),
    responses((status = 200, body = Transfer), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_transfer(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<TransferId>,
) -> ApiResult<Json<Transfer>> {
    Ok(Json(state.app.get_transfer(id).await?))
}

/// Starts a planned transfer, or continues a cancelled or interrupted one.
#[utoipa::path(post, path = "/api/v1/transfers/{transfer_id}/start", tag = "transfers",
    params(("transfer_id" = TransferId, Path)),
    responses(
        (status = 202, body = Transfer),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Not planned, the target is busy or too small"),
        (status = 503, body = ErrorBody, description = "The target is not reachable"),
    ),
    security(("session" = [])))]
pub async fn start_transfer(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<TransferId>,
) -> ApiResult<(StatusCode, Json<Transfer>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.start_transfer(id).await?)))
}

/// Drops a transfer that is not copying. Copies made so far stay.
#[utoipa::path(post, path = "/api/v1/transfers/{transfer_id}/discard", tag = "transfers",
    params(("transfer_id" = TransferId, Path)),
    responses(
        (status = 200, body = Transfer),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The transfer is copying or over"),
    ),
    security(("session" = [])))]
pub async fn discard_transfer(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<TransferId>,
) -> ApiResult<Json<Transfer>> {
    Ok(Json(state.app.discard_transfer(id).await?))
}
