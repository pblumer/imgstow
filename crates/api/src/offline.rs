//! Offline copies and storage usage (STO-03, ADR 0050).

use crate::ApiState;
use crate::error::{ApiJson, ApiPath, ApiResult, ErrorBody};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use imgstow_application::offline::{OfflinePinRequest, OfflineStatus, RootUsage};
use imgstow_domain::LibraryId;

/// What is kept offline in a library and how much of it is stored.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/offline", tag = "offline",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = OfflineStatus), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn offline_status(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<OfflineStatus>> {
    Ok(Json(state.app.offline_status(library).await?))
}

/// Pins or unpins media and albums for offline use; the offline store is
/// brought up to date in the background (job `offline_sync`).
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/offline/pins", tag = "offline",
    params(("library_id" = LibraryId, Path)),
    request_body = OfflinePinRequest,
    responses(
        (status = 200, body = OfflineStatus),
        (status = 400, body = ErrorBody, description = "Nothing chosen, or too many"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn pin_offline(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<OfflinePinRequest>,
) -> ApiResult<Json<OfflineStatus>> {
    Ok(Json(state.app.pin_offline(library, request).await?))
}

/// Brings the offline store up to date now, for example after the storage of
/// pinned media is reachable again.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/offline/sync", tag = "offline",
    params(("library_id" = LibraryId, Path)),
    responses((status = 202, body = OfflineStatus), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn sync_offline(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<(StatusCode, Json<OfflineStatus>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.start_offline_sync(library).await?)))
}

/// Requests and bytes measured per storage root since the start (object
/// storage only).
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/storage-usage", tag = "offline",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<RootUsage>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn storage_usage(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<RootUsage>>> {
    Ok(Json(state.app.storage_usage(library).await?))
}
