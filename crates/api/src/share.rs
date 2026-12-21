//! Share links (IAM-01.4, ADR 0057): managed by a library's administrators,
//! opened by visitors without an account. A visitor's page takes the token
//! from the address fragment (never sent to servers or proxies in a URL) and
//! exchanges it for a cookie that only the shared routes receive. Every
//! request checks the link again, so a revoked or expired link ends at once.

use crate::ApiState;
use crate::error::{ApiError, ApiJson, ApiPath, ApiQuery, ApiResult, ErrorBody};
use crate::routes::{ImageBytes, serve_derivative, stream_video};
use crate::security::{ClientAddr, Identity, SHARE_COOKIE, cookie};
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use imgstow_application::model::PageStart;
use imgstow_application::share::{CreatedShareLink, NewShareLink, OpenShare, ShareLink, SharedAlbum, SharedPage};
use imgstow_application::video_preview::VideoPreviewState;
use imgstow_domain::{AlbumId, AssetId, LibraryId, ShareLinkId};
use serde::Deserialize;
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};

/// A share cookie lasts at most this long; the page opens the link again.
const SHARE_COOKIE_SECONDS: i64 = 12 * 60 * 60;

// ----- management (library administrators) ---------------------------------------

/// The links of an album, newest first (without their tokens).
#[utoipa::path(get, path = "/api/v1/albums/{album_id}/share-links", tag = "sharing",
    params(("album_id" = AlbumId, Path)),
    responses((status = 200, body = [ShareLink]), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn album_links(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<AlbumId>,
) -> ApiResult<Json<Vec<ShareLink>>> {
    Ok(Json(state.app.album_share_links(album).await?))
}

/// Makes a read-only link to an album. The token is in the answer only.
#[utoipa::path(post, path = "/api/v1/albums/{album_id}/share-links", tag = "sharing",
    params(("album_id" = AlbumId, Path)),
    request_body = NewShareLink,
    responses(
        (status = 201, body = CreatedShareLink),
        (status = 400, body = ErrorBody, description = "Invalid validity, or an album folder"),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Too many links for this album"),
    ),
    security(("session" = [])))]
pub async fn create_link(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(album): ApiPath<AlbumId>,
    ApiJson(body): ApiJson<NewShareLink>,
) -> ApiResult<(StatusCode, Json<CreatedShareLink>)> {
    Ok((
        StatusCode::CREATED,
        Json(state.app.create_share_link(me.actor, album, body).await?),
    ))
}

/// Every link of a library, newest first.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/share-links", tag = "sharing",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = [ShareLink]), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn library_links(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<ShareLink>>> {
    Ok(Json(state.app.library_share_links(library).await?))
}

/// Ends a link at once.
#[utoipa::path(delete, path = "/api/v1/share-links/{share_link_id}", tag = "sharing",
    params(("share_link_id" = ShareLinkId, Path)),
    responses((status = 200, body = ShareLink), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn revoke_link(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<ShareLinkId>,
) -> ApiResult<Json<ShareLink>> {
    Ok(Json(state.app.revoke_share_link(id).await?))
}

// ----- visitors ---------------------------------------------------------------------

/// The link a visitor opened, checked on every request.
pub struct Visitor(pub OpenShare);

impl FromRequestParts<ApiState> for Visitor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &ApiState) -> Result<Self, Self::Rejection> {
        let token = cookie(&parts.headers, SHARE_COOKIE)
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthenticated", "open the link again"))?;
        Ok(Self(state.app.open_share(&token).await?))
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenLink {
    /// The token from the link (`/#share=<token>`).
    pub token: String,
}

/// Opens a link: checks its token and sets a cookie for the shared routes.
#[utoipa::path(post, path = "/api/v1/shared/session", tag = "sharing",
    request_body = OpenLink,
    responses(
        (status = 200, body = SharedAlbum),
        (status = 404, body = ErrorBody, description = "Unknown, expired or revoked link"),
        (status = 429, body = ErrorBody, description = "Too many wrong links from this address"),
    ))]
pub async fn open_link(
    State(state): State<ApiState>,
    addr: ClientAddr,
    ApiJson(body): ApiJson<OpenLink>,
) -> ApiResult<Response> {
    let address = addr.key();
    if state.sessions.throttled(&address, None) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_requests",
            "too many invalid links; wait a few minutes",
        ));
    }
    let share = match state.app.open_share(&body.token).await {
        Ok(share) => share,
        Err(err) => {
            state.sessions.record_failure(&address, None);
            return Err(err.into());
        }
    };
    let album = state.app.shared_album(&share).await?;
    let seconds = (share.link.expires_at - OffsetDateTime::now_utc())
        .whole_seconds()
        .min(SHARE_COOKIE_SECONDS);
    let mut response = Json(album).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, state.sessions.share_cookie(&body.token, seconds));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// Forgets the opened link in this browser.
#[utoipa::path(delete, path = "/api/v1/shared/session", tag = "sharing",
    responses((status = 204, description = "Closed")))]
pub async fn close_link(State(state): State<ApiState>) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, state.sessions.clear_share_cookie());
    response
}

/// The shared album.
#[utoipa::path(get, path = "/api/v1/shared/album", tag = "sharing",
    responses((status = 200, body = SharedAlbum), (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("share" = [])))]
pub async fn shared_album(State(state): State<ApiState>, Visitor(share): Visitor) -> ApiResult<Json<SharedAlbum>> {
    Ok(Json(state.app.shared_album(&share).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SharedPageQuery {
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// 1 to 200 (default 100).
    pub limit: Option<u32>,
}

/// The shared album's media in album order.
#[utoipa::path(get, path = "/api/v1/shared/items", tag = "sharing",
    params(SharedPageQuery),
    responses((status = 200, body = SharedPage), (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("share" = [])))]
pub async fn shared_items(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiQuery(query): ApiQuery<SharedPageQuery>,
) -> ApiResult<Json<SharedPage>> {
    let start = query.cursor.map_or(PageStart::Beginning, PageStart::Cursor);
    Ok(Json(
        state
            .app
            .shared_items(&share, start, query.limit.unwrap_or(100))
            .await?,
    ))
}

/// Thumbnail of a shared medium (no metadata).
#[utoipa::path(get, path = "/api/v1/shared/assets/{asset_id}/thumbnail", tag = "sharing",
    params(("asset_id" = AssetId, Path)),
    responses((status = 200, content_type = "image/jpeg", body = ImageBytes), (status = 404, body = ErrorBody)),
    security(("share" = [])))]
pub async fn shared_thumbnail(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    serve_derivative(state.app.shared_picture(&share, asset, false).await?, &headers).await
}

/// Preview of a shared medium (no metadata).
#[utoipa::path(get, path = "/api/v1/shared/assets/{asset_id}/preview", tag = "sharing",
    params(("asset_id" = AssetId, Path)),
    responses((status = 200, content_type = "image/jpeg", body = ImageBytes), (status = 404, body = ErrorBody)),
    security(("share" = [])))]
pub async fn shared_preview(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    serve_derivative(state.app.shared_picture(&share, asset, true).await?, &headers).await
}

/// The preview as a file to save, if the link allows it (no metadata).
#[utoipa::path(get, path = "/api/v1/shared/assets/{asset_id}/download", tag = "sharing",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, content_type = "image/jpeg", body = ImageBytes),
        (status = 403, body = ErrorBody, description = "The link does not allow saving"),
        (status = 404, body = ErrorBody),
    ),
    security(("share" = [])))]
pub async fn shared_download(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let path = state.app.shared_download(&share, asset).await?;
    let mut response = serve_derivative(path, &headers).await?;
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{asset}.jpg\"")) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

/// State of a shared video's converted preview.
#[utoipa::path(get, path = "/api/v1/shared/assets/{asset_id}/video-preview", tag = "sharing",
    params(("asset_id" = AssetId, Path)),
    responses((status = 200, body = VideoPreviewState), (status = 404, body = ErrorBody)),
    security(("share" = [])))]
pub async fn shared_video_state(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiPath(asset): ApiPath<AssetId>,
) -> ApiResult<Json<VideoPreviewState>> {
    Ok(Json(state.app.shared_video_preview(&share, asset, false).await?))
}

/// Starts converting a shared video's preview unless it is ready or running.
#[utoipa::path(post, path = "/api/v1/shared/assets/{asset_id}/video-preview", tag = "sharing",
    params(("asset_id" = AssetId, Path)),
    responses((status = 200, body = VideoPreviewState), (status = 404, body = ErrorBody)),
    security(("share" = [])))]
pub async fn shared_video_start(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiPath(asset): ApiPath<AssetId>,
) -> ApiResult<Json<VideoPreviewState>> {
    Ok(Json(state.app.shared_video_preview(&share, asset, true).await?))
}

/// The converted preview of a shared video (WebM, no metadata) with ranges.
#[utoipa::path(get, path = "/api/v1/shared/assets/{asset_id}/video-preview/file", tag = "sharing",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, content_type = "video/webm", body = ImageBytes),
        (status = 206, description = "The requested byte range"),
        (status = 404, body = ErrorBody),
    ),
    security(("share" = [])))]
pub async fn shared_video_file(
    State(state): State<ApiState>,
    Visitor(share): Visitor,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_video(state.app.shared_video_file(&share, asset).await?, &headers).await
}
