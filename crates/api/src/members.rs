//! Members of a library and their roles (IAM-01.3, ADR 0055).

use crate::ApiState;
use crate::error::{ApiJson, ApiPath, ApiResult, ErrorBody};
use crate::security::Identity;
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use imgstow_application::access::{LibraryMember, MemberRequest};
use imgstow_domain::{LibraryId, UserId};

/// The members of a library and their roles (members see them).
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/members", tag = "libraries",
    params(("library_id" = String, Path)),
    responses((status = 200, body = [LibraryMember]), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_members(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<LibraryMember>>> {
    Ok(Json(state.app.library_members(me.actor, library).await?))
}

/// Adds an account by its user name, or changes its role (library
/// administrators). One administrator always remains.
#[utoipa::path(put, path = "/api/v1/libraries/{library_id}/members", tag = "libraries",
    params(("library_id" = String, Path)),
    request_body = MemberRequest,
    responses(
        (status = 200, body = LibraryMember),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "No such library, or no enabled account of that name"),
        (status = 409, body = ErrorBody, description = "The library would have no administrator"),
    ),
    security(("session" = [])))]
pub async fn set_member(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<MemberRequest>,
) -> ApiResult<Json<LibraryMember>> {
    Ok(Json(state.app.set_library_member(me.actor, library, body).await?))
}

/// Removes a member (library administrators), or leaves the library (the
/// member itself). One administrator always remains.
#[utoipa::path(delete, path = "/api/v1/libraries/{library_id}/members/{user_id}", tag = "libraries",
    params(("library_id" = String, Path), ("user_id" = String, Path)),
    responses(
        (status = 204, description = "Removed"),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The library would have no administrator"),
    ),
    security(("session" = [])))]
pub async fn remove_member(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath((library, user)): ApiPath<(LibraryId, UserId)>,
) -> ApiResult<StatusCode> {
    state.app.remove_library_member(me.actor, library, user).await?;
    Ok(StatusCode::NO_CONTENT)
}
