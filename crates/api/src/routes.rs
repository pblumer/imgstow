//! `/api/v1` handlers. They translate HTTP to application calls and contain no
//! business rules of their own.

use crate::ApiState;
use crate::error::{ApiError, ApiJson, ApiPath, ApiQuery, ApiResult, ErrorBody};
use crate::security::{Identity, session_token};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use futures_util::Stream;
use imgstow_application::FolderPolicy;
use imgstow_application::access::{Permission, Resource};
use imgstow_application::apply_export::{ApplyExportSummary, ApplyMode};
use imgstow_application::events::{AppEvent, Delivery};
use imgstow_application::metrics::MetricsReport;
use imgstow_application::model::Export;
use imgstow_application::model::{
    Album, AlbumItemsResult, AlbumKind, AssetChanges, AssetDetail, AssetPage, AssetVersion, BatchUpdateResult, Facets,
    FileDeletionEntry, FindingKind, FolderFilter, FolderNode, Import, ImportAction, ImportItem, ImportLayout,
    IntegrityReport, Job, JobItemIssue, KindFilter, Library, PageStart, PurgePreview, RuleMatch, SmartAlbum, SmartRule,
    StorageRoot, TagCount, Timeline, TimelineFilter, TimelineOrder, ToolStatus, TrashResult,
};
use imgstow_application::model::{DuplicateDecision, DuplicatePage, DuplicateResolution, DuplicateSummary};
use imgstow_application::model::{GeoArea, MapSettings, MapTiles, MapView, SimilarLevel, SimilarPage, SimilarSummary};
use imgstow_application::photo_export::PhotoExportRequest;
use imgstow_application::video_export::{VideoExportRequest, VideoFormatOption};
use imgstow_application::video_preview::VideoPreviewState;
use imgstow_domain::{
    AlbumId, AssetId, ExportId, Flag, ImportId, JobId, LibraryId, ScanFilter, SearchTerms, SmartAlbumId, StorageRootId,
    TagPath,
};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use utoipa::{IntoParams, ToSchema};

/// Major version of this API. Breaking changes get a new path prefix.
pub const API_VERSION: &str = "1";
/// Major versions this server serves (path prefixes `/api/v<major>`).
pub const API_VERSIONS: &[&str] = &["1"];
/// Additive revision within the major version: grows with every new
/// endpoint or field a client may rely on (ADR 0059). A client that needs a
/// higher revision than the server offers is refused with a plain message.
pub const API_REVISION: u32 = 1;

// ----- health and session ----------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct Health {
    /// Always `ok` when the process answers.
    pub status: String,
    /// imgstow version of the answering process.
    pub version: String,
    /// Major API version (`1` for `/api/v1`).
    pub api_version: String,
    /// All major versions this server serves, oldest first.
    pub api_versions: Vec<String>,
    /// Revision within the major version; clients send theirs as
    /// `X-Imgstow-Api: <major>.<revision>`.
    pub api_revision: u32,
}

/// Liveness and version information. Does not require a session.
#[utoipa::path(get, path = "/api/v1/health", tag = "system",
    responses((status = 200, body = Health)))]
pub async fn health() -> Json<Health> {
    Json(Health {
        status: "ok".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: API_VERSION.into(),
        api_versions: API_VERSIONS.iter().map(|v| (*v).to_owned()).collect(),
        api_revision: API_REVISION,
    })
}

// ----- system ------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderPolicyKind {
    /// Any folder the local user can read (desktop).
    AnyLocalFolder,
    /// Only folders below the operator's media roots (server).
    AllowList,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SystemInfo {
    pub version: String,
    pub api_version: String,
    pub folder_policy: FolderPolicyKind,
    /// Folders below which libraries may reference media (only for `allow_list`).
    pub media_roots: Vec<String>,
    /// External media tools and whether they were found.
    pub tools: Vec<ToolStatus>,
    /// The operator provides storage that libraries can use (ADR 0065).
    pub provided_storage: bool,
    /// Quotas and usage of the provided storage (ADR 0066); absent without.
    pub provided_quota: Option<imgstow_application::s3::ProvidedQuota>,
}

/// Version, folder policy and media tool status.
#[utoipa::path(get, path = "/api/v1/system", tag = "system",
    responses((status = 200, body = SystemInfo), (status = 401, body = ErrorBody)),
    security(("session" = [])))]
pub async fn system(State(state): State<ApiState>) -> Json<SystemInfo> {
    let (folder_policy, media_roots) = match &state.app.config().folder_policy {
        FolderPolicy::AnyLocalFolder => (FolderPolicyKind::AnyLocalFolder, Vec::new()),
        FolderPolicy::AllowList(roots) => (
            FolderPolicyKind::AllowList,
            roots.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        ),
    };
    Json(SystemInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: API_VERSION.into(),
        folder_policy,
        media_roots,
        tools: state.app.media_tools().await,
        provided_storage: state.app.provides_storage(),
        provided_quota: state.app.provided_quota(),
    })
}

/// Runtime metrics since the start: limits, thumbnail cache hit ratio and size,
/// processing times (median, p95), catalog round trips and the memory peak.
#[utoipa::path(get, path = "/api/v1/system/metrics", tag = "system",
    responses((status = 200, body = MetricsReport)),
    security(("session" = [])))]
pub async fn metrics(State(state): State<ApiState>) -> Json<MetricsReport> {
    Json(state.app.metrics())
}

// ----- libraries and folders ---------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateLibrary {
    pub name: String,
}

#[utoipa::path(get, path = "/api/v1/libraries", tag = "libraries",
    responses((status = 200, body = Vec<Library>), (status = 401, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_libraries(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
) -> ApiResult<Json<Vec<Library>>> {
    Ok(Json(state.app.libraries_for(me.actor).await?))
}

#[utoipa::path(post, path = "/api/v1/libraries", tag = "libraries",
    request_body = CreateLibrary,
    responses((status = 201, body = Library), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody)),
    security(("session" = [])))]
pub async fn create_library(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiJson(body): ApiJson<CreateLibrary>,
) -> ApiResult<(StatusCode, Json<Library>)> {
    Ok((
        StatusCode::CREATED,
        Json(state.app.create_library_as(me.actor, &body.name).await?),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddFolder {
    /// Absolute path of an existing folder on the machine that runs imgstow.
    pub path: String,
}

#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/folders", tag = "libraries",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<StorageRoot>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_folders(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<StorageRoot>>> {
    Ok(Json(state.app.list_storage_roots(library).await?))
}

/// References an existing folder read-only. Files in it are never modified.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/folders", tag = "libraries",
    params(("library_id" = LibraryId, Path)),
    request_body = AddFolder,
    responses(
        (status = 201, body = StorageRoot),
        (status = 400, body = ErrorBody, description = "Not an absolute path to a readable folder"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Already referenced or overlapping"),
    ),
    security(("session" = [])))]
pub async fn add_folder(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<AddFolder>,
) -> ApiResult<(StatusCode, Json<StorageRoot>)> {
    let root = state.app.add_referenced_folder(library, &body.path).await?;
    Ok((StatusCode::CREATED, Json(root)))
}

/// Sets up a folder that imgstow manages: imports copy media into it. The folder
/// must be empty, or new inside an existing folder (then it is created).
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/managed-folders", tag = "libraries",
    params(("library_id" = LibraryId, Path)),
    request_body = AddFolder,
    responses(
        (status = 201, body = StorageRoot),
        (status = 400, body = ErrorBody, description = "Not an absolute path, or the parent does not exist"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Not empty, or overlapping another folder"),
    ),
    security(("session" = [])))]
pub async fn add_managed_folder(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<AddFolder>,
) -> ApiResult<(StatusCode, Json<StorageRoot>)> {
    let root = state.app.add_managed_folder(library, &body.path).await?;
    Ok((StatusCode::CREATED, Json(root)))
}

/// Catalogs a bucket of S3 or an S3-compatible service, or a prefix of it,
/// read-only (ADR 0047). The endpoint must be allowed by the installation and
/// the objects listable with the key; the key is kept by the server and never
/// returned.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/s3-roots", tag = "libraries",
    params(("library_id" = LibraryId, Path)),
    request_body = imgstow_application::s3::S3RootRequest,
    responses(
        (status = 201, body = StorageRoot),
        (status = 400, body = ErrorBody, description = "Not a valid endpoint, bucket, prefix or key"),
        (status = 403, body = ErrorBody, description = "Access refused, or the endpoint is not allowed here"),
        (status = 404, body = ErrorBody, description = "Unknown library or bucket"),
        (status = 409, body = ErrorBody, description = "Overlaps a bucket or prefix of the library"),
        (status = 503, body = ErrorBody, description = "The service cannot be reached"),
    ),
    security(("session" = [])))]
pub async fn add_s3_root(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<imgstow_application::s3::S3RootRequest>,
) -> ApiResult<(StatusCode, Json<StorageRoot>)> {
    let root = state.app.add_s3_root(library, body).await?;
    Ok((StatusCode::CREATED, Json(root)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddProvidedStorage {
    /// Shown name; defaults to the prefix.
    #[serde(default)]
    pub display_name: Option<String>,
}

/// Gives the library managed storage in the storage the operator provides
/// (ADR 0065): a prefix of its own below the installation's, reached with the
/// operator's key, which is never shown. Imports can then copy into it.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/provided-storage", tag = "libraries",
    params(("library_id" = LibraryId, Path)),
    request_body = AddProvidedStorage,
    responses(
        (status = 201, body = StorageRoot),
        (status = 404, body = ErrorBody, description = "Unknown library"),
        (status = 409, body = ErrorBody, description = "The library uses the provided storage already"),
        (status = 422, body = ErrorBody, description = "This installation provides no storage"),
        (status = 503, body = ErrorBody, description = "The storage cannot be reached"),
    ),
    security(("session" = [])))]
pub async fn add_provided_storage(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<AddProvidedStorage>,
) -> ApiResult<(StatusCode, Json<StorageRoot>)> {
    let root = state.app.add_provided_root(library, body.display_name).await?;
    Ok((StatusCode::CREATED, Json(root)))
}

// ----- imports -----------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateImport {
    /// Absolute path of the folder to import from; it is only read.
    pub source: String,
    /// A managed folder of the library.
    pub target_root_id: StorageRootId,
    #[serde(default)]
    pub layout: ImportLayout,
}

/// Plans an import (dry run): walks and hashes the source and records what
/// would be copied, skipped as a duplicate, or renamed. Nothing is copied yet.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/imports", tag = "imports",
    params(("library_id" = LibraryId, Path)),
    request_body = CreateImport,
    responses(
        (status = 202, body = Import),
        (status = 400, body = ErrorBody, description = "Invalid source, target not managed, or overlapping"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The managed folder is busy"),
        (status = 503, body = ErrorBody, description = "The managed folder is not reachable"),
    ),
    security(("session" = [])))]
pub async fn create_import(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<CreateImport>,
) -> ApiResult<(StatusCode, Json<Import>)> {
    let import = state
        .app
        .create_import(library, &body.source, body.target_root_id, body.layout)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(import)))
}

// ----- exports ------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateExport {
    /// Absolute path of an existing folder outside the library's folders; the
    /// export is written into a new folder inside it.
    pub parent: String,
    /// Also export media in the trash (default false).
    #[serde(default)]
    pub include_trashed: bool,
    /// Full export: also copy every original, verified by checksum (default false).
    #[serde(default)]
    pub include_originals: bool,
}

/// Starts a metadata-only export of the library (JSON, CSV, XMP sidecars and a
/// manifest with checksums) into a new folder. Originals are not changed.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/exports", tag = "exports",
    params(("library_id" = LibraryId, Path)),
    request_body = CreateExport,
    responses(
        (status = 202, body = Export),
        (status = 400, body = ErrorBody, description = "Not a folder, or inside a library folder"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "An export of this library is running"),
    ),
    security(("session" = [])))]
pub async fn create_export(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<CreateExport>,
) -> ApiResult<(StatusCode, Json<Export>)> {
    let export = state
        .app
        .start_export(library, &body.parent, body.include_trashed, body.include_originals)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(export)))
}

/// Starts an export of photos rendered with their edits (JPEG, PNG, TIFF or
/// WebP, sRGB) into a new folder outside the library folders. Originals are
/// only read and never replaced.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/photo-exports", tag = "exports",
    params(("library_id" = LibraryId, Path)),
    request_body = PhotoExportRequest,
    responses(
        (status = 202, body = Export),
        (status = 400, body = ErrorBody, description = "Invalid settings, not a folder, or inside a library folder"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "An export of this library is running"),
    ),
    security(("session" = [])))]
pub async fn create_photo_export(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<PhotoExportRequest>,
) -> ApiResult<(StatusCode, Json<Export>)> {
    let export = state.app.start_photo_export(library, body).await?;
    Ok((StatusCode::ACCEPTED, Json(export)))
}

/// Video export formats (container and codecs) and whether the installed
/// FFmpeg can make them (VID-01.2, ADR 0044).
#[utoipa::path(get, path = "/api/v1/video-formats", tag = "exports",
    responses((status = 200, body = [VideoFormatOption])),
    security(("session" = [])))]
pub async fn video_formats(State(state): State<ApiState>) -> Json<Vec<VideoFormatOption>> {
    Json(state.app.video_formats())
}

/// Starts an export of videos converted with their edits (trim, turns, flips,
/// sound) into a chosen container and codecs, into a new folder outside the
/// library folders. Every file is checked with ffprobe. Originals are only
/// read and never replaced.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/video-exports", tag = "exports",
    params(("library_id" = LibraryId, Path)),
    request_body = VideoExportRequest,
    responses(
        (status = 202, body = Export),
        (status = 400, body = ErrorBody, description = "Invalid settings, not a folder, or inside a library folder"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "An export of this library is running"),
        (status = 503, body = ErrorBody, description = "The installed FFmpeg cannot make the chosen format"),
    ),
    security(("session" = [])))]
pub async fn create_video_export(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<VideoExportRequest>,
) -> ApiResult<(StatusCode, Json<Export>)> {
    let export = state.app.start_video_export(library, body).await?;
    Ok((StatusCode::ACCEPTED, Json(export)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewApplyExport {
    /// Absolute path of the export folder (the one holding `manifest.json`).
    pub folder: String,
    #[serde(default)]
    pub mode: ApplyMode,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyExport {
    pub folder: String,
    #[serde(default)]
    pub mode: ApplyMode,
    /// `manifest_sha256` of the preview: applies exactly the previewed export.
    pub manifest_sha256: String,
}

/// What applying an imgstow export to the library would change: media found by
/// content checksum, marks, tags, albums and smart albums. Changes nothing.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/export-applications/preview", tag = "exports",
    params(("library_id" = LibraryId, Path)),
    request_body = PreviewApplyExport,
    responses(
        (status = 200, body = ApplyExportSummary),
        (status = 400, body = ErrorBody, description = "Not an export, or changed since it was written"),
        (status = 403, body = ErrorBody, description = "Outside the configured media roots"),
        (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "A newer format version"),
    ),
    security(("session" = [])))]
pub async fn preview_apply_export(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<PreviewApplyExport>,
) -> ApiResult<Json<ApplyExportSummary>> {
    Ok(Json(
        state.app.preview_apply_export(library, &body.folder, body.mode).await?,
    ))
}

/// Applies a previewed imgstow export to the library as a job. Only adds:
/// nothing is removed and originals are not changed.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/export-applications", tag = "exports",
    params(("library_id" = LibraryId, Path)),
    request_body = ApplyExport,
    responses(
        (status = 202, body = Job),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed since the preview, or already being applied"),
    ),
    security(("session" = [])))]
pub async fn apply_export(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(body): ApiJson<ApplyExport>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let job = state
        .app
        .start_apply_export_as(me.actor, library, &body.folder, body.mode, &body.manifest_sha256)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

/// Recent exports of a library, newest first.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/exports", tag = "exports",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<Export>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_exports(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<Export>>> {
    Ok(Json(state.app.list_exports(library).await?))
}

#[utoipa::path(get, path = "/api/v1/exports/{export_id}", tag = "exports",
    params(("export_id" = ExportId, Path)),
    responses((status = 200, body = Export), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_export(State(state): State<ApiState>, ApiPath(id): ApiPath<ExportId>) -> ApiResult<Json<Export>> {
    Ok(Json(state.app.get_export(id).await?))
}

/// Recent imports of a library, newest first (discarded ones are left out).
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/imports", tag = "imports",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<Import>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_imports(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<Import>>> {
    Ok(Json(state.app.list_imports(library).await?))
}

/// An import with its plan summary and progress.
#[utoipa::path(get, path = "/api/v1/imports/{import_id}", tag = "imports",
    params(("import_id" = ImportId, Path)),
    responses((status = 200, body = Import), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_import(State(state): State<ApiState>, ApiPath(id): ApiPath<ImportId>) -> ApiResult<Json<Import>> {
    Ok(Json(state.app.get_import(id).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct ImportItemsQuery {
    /// Only items with this planned action.
    pub action: Option<ImportAction>,
    /// Items after this position (`seq` of the last item of the previous page).
    pub after: Option<u64>,
    /// 1 to 500, default 100.
    pub limit: Option<u32>,
}

/// The files of an import in plan order: what is planned and how far it got.
#[utoipa::path(get, path = "/api/v1/imports/{import_id}/items", tag = "imports",
    params(("import_id" = ImportId, Path), ImportItemsQuery),
    responses((status = 200, body = Vec<ImportItem>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn import_items(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<ImportId>,
    ApiQuery(query): ApiQuery<ImportItemsQuery>,
) -> ApiResult<Json<Vec<ImportItem>>> {
    Ok(Json(
        state
            .app
            .import_items(id, query.action, query.after, query.limit.unwrap_or(100))
            .await?,
    ))
}

/// Copies a planned import into its managed folder, or continues a cancelled
/// or interrupted copy. The source is only read.
#[utoipa::path(post, path = "/api/v1/imports/{import_id}/start", tag = "imports",
    params(("import_id" = ImportId, Path)),
    responses(
        (status = 202, body = Import),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Not planned, or the managed folder is busy"),
        (status = 503, body = ErrorBody, description = "The managed folder is not reachable"),
    ),
    security(("session" = [])))]
pub async fn start_import(
    State(state): State<ApiState>,
    ApiPath(id): ApiPath<ImportId>,
) -> ApiResult<(StatusCode, Json<Import>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.start_import(id).await?)))
}

/// Drops a plan that is not being copied. Already copied media stay.
#[utoipa::path(post, path = "/api/v1/imports/{import_id}/discard", tag = "imports",
    params(("import_id" = ImportId, Path)),
    responses(
        (status = 200, body = Import),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Planning or copying"),
    ),
    security(("session" = [])))]
pub async fn discard_import(State(state): State<ApiState>, ApiPath(id): ApiPath<ImportId>) -> ApiResult<Json<Import>> {
    Ok(Json(state.app.discard_import(id).await?))
}

// ----- jobs --------------------------------------------------------------------

/// Starts an incremental scan of a referenced folder.
#[utoipa::path(post, path = "/api/v1/folders/{folder_id}/scans", tag = "jobs",
    params(("folder_id" = StorageRootId, Path)),
    responses(
        (status = 202, body = Job),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "A scan of this folder is already running"),
    ),
    security(("session" = [])))]
pub async fn start_scan(
    State(state): State<ApiState>,
    ApiPath(folder): ApiPath<StorageRootId>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.start_scan(folder).await?)))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IntegrityCheckRequest {
    /// Also read every present file and compare its SHA-256 (slow).
    #[serde(default)]
    pub verify_content: bool,
}

/// Starts an integrity check of the library's catalog and folders. It only
/// reads: nothing is changed, findings come with suggestions (OPS-01.3).
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/integrity-checks", tag = "jobs",
    params(("library_id" = LibraryId, Path)),
    request_body = IntegrityCheckRequest,
    responses(
        (status = 202, body = Job),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "A check of this library is already running"),
    ),
    security(("session" = [])))]
pub async fn start_integrity_check(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<IntegrityCheckRequest>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let job = state.app.start_integrity_check(library, request.verify_content).await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReportQuery {
    /// Only findings of this kind.
    pub kind: Option<FindingKind>,
    /// Maximum number of findings (1 to 1000, default 200).
    pub limit: Option<u32>,
}

/// Findings of an integrity check: counts per kind and the findings.
#[utoipa::path(get, path = "/api/v1/jobs/{job_id}/integrity-report", tag = "jobs",
    params(("job_id" = JobId, Path), ReportQuery),
    responses((status = 200, body = IntegrityReport), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn integrity_report(
    State(state): State<ApiState>,
    ApiPath(job): ApiPath<JobId>,
    ApiQuery(query): ApiQuery<ReportQuery>,
) -> ApiResult<Json<IntegrityReport>> {
    Ok(Json(
        state
            .app
            .integrity_report(job, query.kind, query.limit.unwrap_or(200))
            .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LimitQuery {
    /// Maximum number of entries.
    pub limit: Option<u32>,
}

#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/jobs", tag = "jobs",
    params(("library_id" = LibraryId, Path), LimitQuery),
    responses((status = 200, body = Vec<Job>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_jobs(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<LimitQuery>,
) -> ApiResult<Json<Vec<Job>>> {
    Ok(Json(state.app.list_jobs(library, query.limit.unwrap_or(50)).await?))
}

#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/events", tag = "jobs",
    params(("library_id" = LibraryId, Path)),
    responses(
        (status = 200, content_type = "text/event-stream", body = Job,
         description = "Server-sent events. `job`: a job of this library was created, made progress or \
finished (data: the job). `assets`: ratings, flags or tags of media changed (data: `{\"ids\": [...]}`). \
`albums`: albums or their media changed; reload albums and album views. \
`library`: settings, members or roles changed; reload the libraries. \
`resync`: events were missed; reload jobs and assets. A comment line is \
sent every 15 s to keep the connection open."),
        (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn library_events(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    headers: HeaderMap,
) -> ApiResult<(
    [(header::HeaderName, HeaderValue); 1],
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
)> {
    let events = state.app.subscribe(library).await?;
    // Session and membership are checked again before every event: signing
    // out, the idle timeout, a disabled account or leaving the library ends
    // the stream instead of leaking further changes (ADR 0060).
    let token = session_token(&headers).ok_or_else(ApiError::unauthenticated)?;
    let sessions = state.sessions.clone();
    let app = state.app.clone();
    let watch = (events, sessions, app, token);
    let stream = futures_util::stream::unfold(watch, move |(mut events, sessions, app, token)| async move {
        let delivery = events.next().await?;
        let Ok(Some(identity)) = sessions.identify(&token).await else {
            return None;
        };
        if app
            .authorize(identity.actor, Resource::Library(library), Permission::View)
            .await
            .is_err()
        {
            return None;
        }
        let event = match delivery {
            Delivery::Event(AppEvent::Job { job }) => Event::default()
                .event("job")
                .data(serde_json::to_string(&job).unwrap_or_default()),
            Delivery::Event(AppEvent::Albums { .. }) => Event::default().event("albums").data("{}"),
            Delivery::Event(AppEvent::Library { .. }) => Event::default().event("library").data("{}"),
            Delivery::Event(AppEvent::Assets { ids, .. }) => Event::default()
                .event("assets")
                .data(serde_json::json!({ "ids": ids }).to_string()),
            Delivery::Missed => Event::default().event("resync").data("{}"),
        };
        Some((Ok(event), (events, sessions, app, token)))
    });
    let sse = Sse::new(stream).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(15)));
    // Like every API response: never stored (axum's default for SSE is no-cache).
    Ok(([(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))], sse))
}

#[utoipa::path(get, path = "/api/v1/jobs/{job_id}", tag = "jobs",
    params(("job_id" = JobId, Path)),
    responses((status = 200, body = Job), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_job(State(state): State<ApiState>, ApiPath(job): ApiPath<JobId>) -> ApiResult<Json<Job>> {
    Ok(Json(state.app.get_job(job).await?))
}

/// Requests cancellation. The job stops at the next file and ends as `cancelled`.
#[utoipa::path(post, path = "/api/v1/jobs/{job_id}/cancel", tag = "jobs",
    params(("job_id" = JobId, Path)),
    responses(
        (status = 202, body = Job),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The job has already finished"),
    ),
    security(("session" = [])))]
pub async fn cancel_job(
    State(state): State<ApiState>,
    ApiPath(job): ApiPath<JobId>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.cancel_job(job).await?)))
}

/// Pauses a running scan. It stops at the next file and ends as `paused`;
/// everything cataloged so far is kept.
#[utoipa::path(post, path = "/api/v1/jobs/{job_id}/pause", tag = "jobs",
    params(("job_id" = JobId, Path)),
    responses(
        (status = 202, body = Job),
        (status = 400, body = ErrorBody, description = "Not a scan"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The job is not running"),
    ),
    security(("session" = [])))]
pub async fn pause_job(
    State(state): State<ApiState>,
    ApiPath(job): ApiPath<JobId>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.pause_job(job).await?)))
}

/// Resumes a paused or interrupted scan as the same job; files it already saw
/// are skipped.
#[utoipa::path(post, path = "/api/v1/jobs/{job_id}/resume", tag = "jobs",
    params(("job_id" = JobId, Path)),
    responses(
        (status = 202, body = Job),
        (status = 400, body = ErrorBody, description = "Not a scan"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Not paused or interrupted, a scan of the folder is running, or the folder was scanned again since"),
    ),
    security(("session" = [])))]
pub async fn resume_job(
    State(state): State<ApiState>,
    ApiPath(job): ApiPath<JobId>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    Ok((StatusCode::ACCEPTED, Json(state.app.resume_scan(job).await?)))
}

/// Replaces the filter rules of a folder (include and exclude patterns); the
/// next scan applies them.
#[utoipa::path(put, path = "/api/v1/folders/{folder_id}/scan-filter", tag = "libraries",
    params(("folder_id" = StorageRootId, Path)),
    request_body = ScanFilter,
    responses(
        (status = 200, body = StorageRoot),
        (status = 400, body = ErrorBody, description = "Invalid pattern or too many"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn set_scan_filter(
    State(state): State<ApiState>,
    ApiPath(folder): ApiPath<StorageRootId>,
    ApiJson(filter): ApiJson<ScanFilter>,
) -> ApiResult<Json<StorageRoot>> {
    Ok(Json(state.app.set_scan_filter(folder, filter).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AutoScanRequest {
    /// Minutes between automatic rescans (5 to 10080), or null for manual scans only.
    pub minutes: Option<u32>,
}

/// Sets how often a folder is rescanned automatically (periodic reconciliation).
#[utoipa::path(put, path = "/api/v1/folders/{folder_id}/auto-scan", tag = "libraries",
    params(("folder_id" = StorageRootId, Path)),
    request_body = AutoScanRequest,
    responses(
        (status = 200, body = StorageRoot),
        (status = 400, body = ErrorBody, description = "Interval out of range"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn set_auto_scan(
    State(state): State<ApiState>,
    ApiPath(folder): ApiPath<StorageRootId>,
    ApiJson(request): ApiJson<AutoScanRequest>,
) -> ApiResult<Json<StorageRoot>> {
    Ok(Json(state.app.set_auto_scan(folder, request.minutes).await?))
}

#[utoipa::path(get, path = "/api/v1/jobs/{job_id}/issues", tag = "jobs",
    params(("job_id" = JobId, Path), LimitQuery),
    responses((status = 200, body = Vec<JobItemIssue>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn job_issues(
    State(state): State<ApiState>,
    ApiPath(job): ApiPath<JobId>,
    ApiQuery(query): ApiQuery<LimitQuery>,
) -> ApiResult<Json<Vec<JobItemIssue>>> {
    Ok(Json(state.app.job_issues(job, query.limit.unwrap_or(200)).await?))
}

// ----- assets ------------------------------------------------------------------

/// Which media a timeline shows and in which order (shared by the asset list
/// and the timeline summary).
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TimelineQuery {
    /// Only media in this referenced folder (storage root).
    pub folder: Option<StorageRootId>,
    /// Subfolder relative to `folder`; empty or absent for its top level.
    pub path: Option<String>,
    /// With `folder`: include media in subfolders (default false).
    pub recursive: Option<bool>,
    /// Only photos (including raw) or only videos.
    pub kind: Option<KindFilter>,
    /// By local capture time, `newest` (default) or `oldest` first, or
    /// `manual`: an album's own order (needs `album`; one group, day `""`).
    pub order: Option<TimelineOrder>,
    /// At least this many stars (1 to 5).
    pub min_rating: Option<u8>,
    /// Only favourites (`true`).
    pub favorite: Option<bool>,
    /// Only picks, rejects or unflagged media.
    pub flag: Option<Flag>,
    /// This tag and every tag below it, e.g. `Travel/Italy`.
    pub tag: Option<String>,
    /// Only media in this album.
    pub album: Option<AlbumId>,
    /// Only media matching this smart album's rule.
    pub smart_album: Option<SmartAlbumId>,
    /// `true`: the trash (only trashed media) instead of the library.
    pub trash: Option<bool>,
    /// Text search, up to 8 whitespace-separated terms (200 characters); each
    /// must occur in a file path, tag, album name, camera, lens or format,
    /// ignoring case and accents. Empty or blank: no search.
    pub q: Option<String>,
    /// Only media with a GPS position in this area: `south,west,north,east`
    /// in degrees (`west` greater than `east` crosses the 180° meridian).
    pub area: Option<String>,
    /// Only media on this kind of storage, or with an offline copy (ADR 0050).
    pub storage: Option<imgstow_application::model::StorageFilter>,
}

impl TimelineQuery {
    fn into_filter(self) -> ApiResult<TimelineFilter> {
        let folder = match (self.folder, self.path) {
            (Some(root), path) => Some(FolderFilter {
                root,
                path: path.unwrap_or_default(),
                recursive: self.recursive.unwrap_or(false),
            }),
            (None, Some(_)) => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_input",
                    "path needs folder",
                ));
            }
            (None, None) => None,
        };
        let tag = self
            .tag
            .as_deref()
            .map(TagPath::new)
            .transpose()
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "invalid_input", e.to_string()))?;
        let search = match self.q.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(text) => Some(
                SearchTerms::parse(text)
                    .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "invalid_input", e.to_string()))?,
            ),
        };
        let area = self
            .area
            .as_deref()
            .map(GeoArea::parse)
            .transpose()
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "invalid_input", e))?;
        Ok(TimelineFilter {
            area,
            search,
            storage: self.storage,
            folder,
            kind: self.kind,
            order: self.order.unwrap_or_default(),
            min_rating: self.min_rating,
            favorite: self.favorite.unwrap_or(false),
            flag: self.flag,
            tag,
            album: self.album,
            smart_album: self.smart_album,
            rule: None,
            trash: self.trash.unwrap_or(false),
            marks_of: None,
        })
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// Random access: start at capture day `YYYY-MM-DD` (in the timeline order;
    /// empty in the manual order) and skip `offset` of its media. Positions
    /// come from the timeline summary.
    pub day: Option<String>,
    /// With `day`: media of that day to skip.
    pub offset: Option<u32>,
    /// Page size, 1 to 500.
    pub limit: Option<u32>,
}

/// Timeline of a library by local capture time; optionally one folder or kind.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/assets", tag = "assets",
    params(("library_id" = LibraryId, Path), TimelineQuery, PageQuery),
    responses(
        (status = 200, body = AssetPage),
        (status = 400, body = ErrorBody, description = "Invalid cursor, day or folder path, path without folder, or cursor together with day"),
        (status = 404, body = ErrorBody, description = "Unknown library, or folder not in this library"),
    ),
    security(("session" = [])))]
pub async fn list_assets(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(timeline): ApiQuery<TimelineQuery>,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<AssetPage>> {
    let start = match (page.cursor, page.day) {
        (Some(_), Some(_)) => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "use either cursor or day",
            ));
        }
        (Some(cursor), None) => PageStart::Cursor(cursor),
        (None, Some(day)) => PageStart::Day {
            day,
            offset: page.offset.unwrap_or(0),
        },
        (None, None) => PageStart::Beginning,
    };
    let filter = state.app.filter_for(me.actor, timeline.into_filter()?);
    let mut page = state
        .app
        .list_assets(library, filter, start, page.limit.unwrap_or(200))
        .await?;
    state.app.with_personal_marks(me.actor, &mut page.items).await?;
    Ok(Json(page))
}

/// Changes for several media at once. Absent fields stay unchanged.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetChangeRequest {
    /// Media with the revision the change is based on (1 to 5000).
    pub items: Vec<AssetVersion>,
    /// Stars 0 (clear) to 5.
    pub rating: Option<u8>,
    pub favorite: Option<bool>,
    pub flag: Option<Flag>,
    /// Tag paths to add, e.g. `Travel/Italy`; created on first use.
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
}

/// Sets ratings, favourites, flags and tags of several media in one transaction.
/// Media changed since the given revision are listed as conflicts and left
/// unchanged; nothing is overwritten silently.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/assets/changes", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = AssetChangeRequest,
    responses(
        (status = 200, body = BatchUpdateResult),
        (status = 400, body = ErrorBody, description = "Empty or too large batch, invalid rating or tag, duplicate media"),
        (status = 404, body = ErrorBody, description = "Unknown library"),
    ),
    security(("session" = [])))]
pub async fn change_assets(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<AssetChangeRequest>,
) -> ApiResult<Json<BatchUpdateResult>> {
    let tags = |paths: Vec<String>| -> ApiResult<Vec<TagPath>> {
        paths
            .iter()
            .map(|p| {
                TagPath::new(p).map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "invalid_input", e.to_string()))
            })
            .collect()
    };
    let changes = AssetChanges {
        rating: request.rating,
        favorite: request.favorite,
        flag: request.flag,
        add_tags: tags(request.add_tags)?,
        remove_tags: tags(request.remove_tags)?,
    };
    Ok(Json(
        state
            .app
            .update_assets_as(me.actor, library, request.items, changes)
            .await?,
    ))
}

/// Albums and album folders of a library, sorted by name; the client builds
/// the tree from `parent_id`.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/albums", tag = "albums",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<Album>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_albums(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<Album>>> {
    Ok(Json(state.app.list_albums(library).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateAlbumRequest {
    pub name: String,
    pub kind: AlbumKind,
    /// Album folder to create it in; top level when absent.
    pub parent_id: Option<AlbumId>,
}

/// Creates an album or album folder.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/albums", tag = "albums",
    params(("library_id" = LibraryId, Path)),
    request_body = CreateAlbumRequest,
    responses(
        (status = 201, body = Album),
        (status = 400, body = ErrorBody, description = "Invalid name, parent is not a folder, nested too deep"),
        (status = 404, body = ErrorBody, description = "Unknown library or parent"),
        (status = 409, body = ErrorBody, description = "A sibling has the same name"),
    ),
    security(("session" = [])))]
pub async fn create_album(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<CreateAlbumRequest>,
) -> ApiResult<(StatusCode, Json<Album>)> {
    let album = state
        .app
        .create_album(library, request.parent_id, request.kind, &request.name)
        .await?;
    Ok((StatusCode::CREATED, Json(album)))
}

/// Distinguishes an absent field (`None`) from an explicit `null` (`Some(None)`).
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAlbumRequest {
    /// The revision the change is based on.
    pub revision: u64,
    pub name: Option<String>,
    /// Folder to move to; `null` moves to the top level, absent keeps it.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<AlbumId>, nullable)]
    pub parent_id: Option<Option<AlbumId>>,
    /// Medium of the album to show as its cover; `null` returns to the first
    /// medium in album order, absent keeps it.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<AssetId>, nullable)]
    pub cover_id: Option<Option<AssetId>>,
}

/// Renames and/or moves an album or folder, or chooses an album's cover.
#[utoipa::path(patch, path = "/api/v1/albums/{album_id}", tag = "albums",
    params(("album_id" = AlbumId, Path)),
    request_body = UpdateAlbumRequest,
    responses(
        (status = 200, body = Album),
        (status = 400, body = ErrorBody, description = "Invalid name or target, a folder into itself, nested too deep, cover not in the album"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere (stale revision) or name taken"),
    ),
    security(("session" = [])))]
pub async fn update_album(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<AlbumId>,
    ApiJson(request): ApiJson<UpdateAlbumRequest>,
) -> ApiResult<Json<Album>> {
    Ok(Json(
        state
            .app
            .update_album(
                album,
                request.revision,
                request.name.as_deref(),
                request.parent_id,
                request.cover_id,
            )
            .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct RevisionQuery {
    /// The revision the deletion is based on.
    pub revision: u64,
}

/// Deletes an album (its media stay in the library and in other albums) or an
/// empty album folder.
#[utoipa::path(delete, path = "/api/v1/albums/{album_id}", tag = "albums",
    params(("album_id" = AlbumId, Path), RevisionQuery),
    responses(
        (status = 204),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere, or the folder is not empty"),
    ),
    security(("session" = [])))]
pub async fn delete_album(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<AlbumId>,
    ApiQuery(query): ApiQuery<RevisionQuery>,
) -> ApiResult<StatusCode> {
    state.app.delete_album(album, query.revision).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AlbumItemsRequest {
    #[serde(default)]
    pub add: Vec<AssetId>,
    #[serde(default)]
    pub remove: Vec<AssetId>,
}

/// Adds media to an album and removes others (1 to 5000 in all). Files are
/// never copied or deleted.
#[utoipa::path(post, path = "/api/v1/albums/{album_id}/items", tag = "albums",
    params(("album_id" = AlbumId, Path)),
    request_body = AlbumItemsRequest,
    responses(
        (status = 200, body = AlbumItemsResult),
        (status = 400, body = ErrorBody, description = "Empty or too large, duplicates, or an album folder"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn change_album_items(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<AlbumId>,
    ApiJson(request): ApiJson<AlbumItemsRequest>,
) -> ApiResult<Json<AlbumItemsResult>> {
    Ok(Json(
        state.app.change_album_items(album, request.add, request.remove).await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AlbumOrderRequest {
    /// The album revision the move is based on.
    pub revision: u64,
    /// Media to move (1 to 5000), in the order they should take. Media not in
    /// the album are skipped.
    pub items: Vec<AssetId>,
    /// Put them before this medium of the album; at the end when absent.
    pub before: Option<AssetId>,
}

/// Moves media to a new place in the album's manual order (`order=manual`).
#[utoipa::path(post, path = "/api/v1/albums/{album_id}/order", tag = "albums",
    params(("album_id" = AlbumId, Path)),
    request_body = AlbumOrderRequest,
    responses(
        (status = 200, body = Album, description = "The album with its new revision"),
        (status = 400, body = ErrorBody, description = "Empty or too large, duplicates, an album folder, or a target that is not in the album or is moved itself"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere (stale revision)"),
    ),
    security(("session" = [])))]
pub async fn reorder_album(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<AlbumId>,
    ApiJson(request): ApiJson<AlbumOrderRequest>,
) -> ApiResult<Json<Album>> {
    let change = imgstow_application::model::AlbumReorder {
        revision: request.revision,
        items: request.items,
        before: request.before,
    };
    Ok(Json(state.app.reorder_album(album, change).await?))
}

// ----- duplicates -----------------------------------------------------------------

/// Counts of bit-identical duplicates in the library (media outside the trash).
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/duplicates/summary", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = DuplicateSummary), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn duplicate_summary(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<DuplicateSummary>> {
    Ok(Json(state.app.duplicate_summary(library).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct DuplicatesQuery {
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// Groups per page, 1 to 100, default 20.
    pub limit: Option<u32>,
    /// `true`: the groups marked as intended instead of the open ones.
    pub ignored: Option<bool>,
}

/// Groups of media with the same content (SHA-256), largest files first, with
/// details to compare them and a suggestion which one to keep.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/duplicates", tag = "assets",
    params(("library_id" = LibraryId, Path), DuplicatesQuery),
    responses(
        (status = 200, body = DuplicatePage),
        (status = 400, body = ErrorBody, description = "Invalid cursor"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn duplicate_groups(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<DuplicatesQuery>,
) -> ApiResult<Json<DuplicatePage>> {
    Ok(Json(
        state
            .app
            .duplicate_groups(
                library,
                query.cursor.as_deref(),
                query.limit,
                query.ignored.unwrap_or(false),
            )
            .await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveDuplicatesRequest {
    /// 1 to 100 groups.
    pub decisions: Vec<DuplicateDecision>,
    /// Let the kept medium take over the highest rating, the favourite mark,
    /// tags and albums of the others (default true).
    #[serde(default = "default_true")]
    pub merge: bool,
}

fn default_true() -> bool {
    true
}

/// Keeps one medium per group and moves the others to the trash (restorable;
/// files are not touched). Groups that changed meanwhile are reported as stale
/// and left unchanged.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/duplicates/resolve", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = ResolveDuplicatesRequest,
    responses(
        (status = 200, body = DuplicateResolution),
        (status = 400, body = ErrorBody, description = "Empty or too large, a medium twice, nothing to trash"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn resolve_duplicates(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<ResolveDuplicatesRequest>,
) -> ApiResult<Json<DuplicateResolution>> {
    Ok(Json(
        state
            .app
            .resolve_duplicates(library, request.decisions, request.merge)
            .await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IgnoreDuplicatesRequest {
    /// SHA-256 of the group (lower-case hex).
    pub sha256: String,
    /// `true`: the copies are intended; `false`: show the group again.
    pub ignored: bool,
}

/// Marks a group as intended, so it no longer counts as a duplicate, or undoes that.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/duplicates/ignore", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = IgnoreDuplicatesRequest,
    responses(
        (status = 204),
        (status = 400, body = ErrorBody, description = "Not a SHA-256"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn ignore_duplicates(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<IgnoreDuplicatesRequest>,
) -> ApiResult<StatusCode> {
    state
        .app
        .set_duplicate_ignored(library, &request.sha256, request.ignored)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- map -----------------------------------------------------------------------

/// Where the map's background comes from.
#[utoipa::path(get, path = "/api/v1/settings/map", tag = "system",
    responses((status = 200, body = MapSettings), (status = 401, body = ErrorBody)),
    security(("session" = [])))]
pub async fn map_settings(State(state): State<ApiState>) -> ApiResult<Json<MapSettings>> {
    Ok(Json(state.app.map_settings().await?))
}

/// Chooses the map's background: offline (the default), OpenStreetMap,
/// swisstopo or another `https://` tile provider. Only after this choice does
/// the browser load map tiles from the internet.
#[utoipa::path(put, path = "/api/v1/settings/map", tag = "system",
    request_body = MapTiles,
    responses(
        (status = 200, body = MapSettings),
        (status = 400, body = ErrorBody, description = "Invalid tile URL or credit"),
    ),
    security(("session" = [])))]
pub async fn set_map_settings(
    State(state): State<ApiState>,
    ApiJson(tiles): ApiJson<MapTiles>,
) -> ApiResult<Json<MapSettings>> {
    Ok(Json(state.app.set_map_tiles(tiles).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MapQuery {
    /// The visible part of the map: `south,west,north,east` in degrees.
    pub view: String,
    /// Zoom level of the map, 0 (world) to 19.
    pub zoom: u8,
}

/// Media with a position in the visible part of the map, grouped for the zoom
/// level, with the same filters as the timeline.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/map", tag = "assets",
    params(("library_id" = LibraryId, Path), MapQuery, TimelineQuery),
    responses(
        (status = 200, body = MapView),
        (status = 400, body = ErrorBody, description = "Invalid view, zoom or filter"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn map(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(map): ApiQuery<MapQuery>,
    ApiQuery(timeline): ApiQuery<TimelineQuery>,
) -> ApiResult<Json<MapView>> {
    let view = GeoArea::parse(&map.view).map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "invalid_input", e))?;
    let filter = state.app.filter_for(me.actor, timeline.into_filter()?);
    Ok(Json(state.app.map(library, filter, view, map.zoom).await?))
}

// ----- similar photos ------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct SimilarSummaryQuery {
    /// How alike photos must be (default `close`).
    pub level: Option<SimilarLevel>,
}

/// Counts of similar photos in the library and how far comparing them is.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/similar/summary", tag = "assets",
    params(("library_id" = LibraryId, Path), SimilarSummaryQuery),
    responses((status = 200, body = SimilarSummary), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn similar_summary(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<SimilarSummaryQuery>,
) -> ApiResult<Json<SimilarSummary>> {
    Ok(Json(
        state
            .app
            .similar_summary(library, query.level.unwrap_or_default())
            .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct SimilarQuery {
    /// How alike photos must be (default `close`).
    pub level: Option<SimilarLevel>,
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// Groups per page, 1 to 50, default 20.
    pub limit: Option<u32>,
    /// `true`: the groups marked as checked instead of the open ones.
    pub ignored: Option<bool>,
}

/// Groups of photos that look alike (perceptual hash), newest first. Similar
/// is not identical: nothing happens until the user decides.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/similar", tag = "assets",
    params(("library_id" = LibraryId, Path), SimilarQuery),
    responses(
        (status = 200, body = SimilarPage),
        (status = 400, body = ErrorBody, description = "Invalid cursor"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn similar_groups(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<SimilarQuery>,
) -> ApiResult<Json<SimilarPage>> {
    Ok(Json(
        state
            .app
            .similar_groups(
                library,
                query.level.unwrap_or_default(),
                query.cursor.as_deref(),
                query.limit,
                query.ignored.unwrap_or(false),
            )
            .await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IgnoreSimilarRequest {
    /// The group's `contents` (SHA-256, lower-case hex), 1 to 1000.
    pub contents: Vec<String>,
    /// `true`: checked, keep as they are; `false`: show the group again.
    pub ignored: bool,
}

/// Marks a group of similar photos as checked, or undoes that. A photo that
/// joins the group later shows it again.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/similar/ignore", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = IgnoreSimilarRequest,
    responses(
        (status = 204),
        (status = 400, body = ErrorBody, description = "Empty, too many, or not a SHA-256"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn ignore_similar(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<IgnoreSimilarRequest>,
) -> ApiResult<StatusCode> {
    state
        .app
        .set_similar_ignored(library, request.contents, request.ignored)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- trash -------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TrashRequest {
    /// 1 to 5000 media of the library.
    pub ids: Vec<AssetId>,
}

/// Moves media to the trash: they disappear from every view and album but stay
/// in the catalog until the retention period ends. Files are not touched.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/trash", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = TrashRequest,
    responses(
        (status = 200, body = TrashResult),
        (status = 400, body = ErrorBody, description = "Empty or too large, duplicates"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn trash_assets(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<TrashRequest>,
) -> ApiResult<Json<TrashResult>> {
    Ok(Json(state.app.trash_assets(library, request.ids).await?))
}

/// Brings media back from the trash.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/trash/restore", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = TrashRequest,
    responses(
        (status = 200, body = TrashResult),
        (status = 400, body = ErrorBody, description = "Empty or too large, duplicates"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn restore_assets(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<TrashRequest>,
) -> ApiResult<Json<TrashResult>> {
    Ok(Json(state.app.restore_assets(library, request.ids).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PurgeRequest {
    /// 1 to 5000 media of the library.
    pub ids: Vec<AssetId>,
    /// Also delete their copies in managed folders (never in referenced folders).
    #[serde(default)]
    pub delete_files: bool,
}

/// Removes media in the trash from the catalog for good (media outside the
/// trash are ignored). Files in referenced folders stay; scans leave them out
/// while they are unchanged. With `delete_files`, copies in managed folders are
/// deleted when they still are the cataloged files (ADR 0028); a medium whose
/// file could not be deleted stays in the trash.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/trash/purge", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = PurgeRequest,
    responses(
        (status = 200, body = TrashResult),
        (status = 400, body = ErrorBody, description = "Empty or too large, duplicates"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn purge_assets(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<PurgeRequest>,
) -> ApiResult<Json<TrashResult>> {
    Ok(Json(
        state
            .app
            .purge_assets(library, request.ids, request.delete_files)
            .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EmptyTrashQuery {
    /// Also delete the copies in managed folders (never in referenced folders).
    #[serde(default)]
    pub delete_files: bool,
}

/// Removes every medium in the trash from the catalog (see `trash/purge`).
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/trash/empty", tag = "assets",
    params(("library_id" = LibraryId, Path), EmptyTrashQuery),
    responses((status = 200, body = TrashResult), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn empty_trash(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<EmptyTrashQuery>,
) -> ApiResult<Json<TrashResult>> {
    Ok(Json(state.app.empty_trash(library, query.delete_files).await?))
}

/// The journal of files deleted from managed folders, newest first.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/file-deletions", tag = "assets",
    params(("library_id" = LibraryId, Path), LimitQuery),
    responses((status = 200, body = Vec<FileDeletionEntry>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn file_deletions(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<LimitQuery>,
) -> ApiResult<Json<Vec<FileDeletionEntry>>> {
    Ok(Json(
        state.app.file_deletions(library, query.limit.unwrap_or(200)).await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PurgePreviewRequest {
    /// 1 to 5000 media of the library; absent or null for the whole trash.
    #[serde(default)]
    pub ids: Option<Vec<AssetId>>,
}

/// What removing media for good would touch: how many media, and their copies
/// in managed folders (which can be deleted) and in referenced folders (never).
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/trash/purge-preview", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    request_body = PurgePreviewRequest,
    responses(
        (status = 200, body = PurgePreview),
        (status = 400, body = ErrorBody, description = "Empty or too large, duplicates"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn purge_preview(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<PurgePreviewRequest>,
) -> ApiResult<Json<PurgePreview>> {
    Ok(Json(state.app.purge_preview(library, request.ids).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateLibraryRequest {
    /// Days media stay in the trash, 1 to 3650.
    pub trash_retention_days: u32,
}

/// Changes library settings (the trash retention).
#[utoipa::path(patch, path = "/api/v1/libraries/{library_id}", tag = "libraries",
    params(("library_id" = LibraryId, Path)),
    request_body = UpdateLibraryRequest,
    responses(
        (status = 200, body = Library),
        (status = 400, body = ErrorBody, description = "Retention out of range"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn update_library(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<UpdateLibraryRequest>,
) -> ApiResult<Json<Library>> {
    let mut updated = state
        .app
        .set_trash_retention(library, request.trash_retention_days)
        .await?;
    if matches!(me.actor, imgstow_application::accounts::Actor::User { .. }) {
        updated.role = state.app.library_role(me.actor, library).await?;
    }
    Ok(Json(updated))
}

// ----- smart albums --------------------------------------------------------------

/// Smart albums of a library, sorted by name.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/smart-albums", tag = "albums",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<SmartAlbum>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_smart_albums(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<SmartAlbum>>> {
    Ok(Json(state.app.list_smart_albums(library).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSmartAlbumRequest {
    pub name: String,
    pub rule: SmartRule,
}

/// Creates a smart album from a rule.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/smart-albums", tag = "albums",
    params(("library_id" = LibraryId, Path)),
    request_body = CreateSmartAlbumRequest,
    responses(
        (status = 201, body = SmartAlbum),
        (status = 400, body = ErrorBody, description = "Invalid name or rule"),
        (status = 404, body = ErrorBody, description = "Unknown library or storage root"),
        (status = 409, body = ErrorBody, description = "Name taken"),
    ),
    security(("session" = [])))]
pub async fn create_smart_album(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(request): ApiJson<CreateSmartAlbumRequest>,
) -> ApiResult<(StatusCode, Json<SmartAlbum>)> {
    let album = state
        .app
        .create_smart_album(library, &request.name, request.rule)
        .await?;
    Ok((StatusCode::CREATED, Json(album)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateSmartAlbumRequest {
    /// The revision the change is based on.
    pub revision: u64,
    pub name: Option<String>,
    /// Replaces the whole rule.
    pub rule: Option<SmartRule>,
}

/// Renames a smart album and/or replaces its rule.
#[utoipa::path(patch, path = "/api/v1/smart-albums/{smart_album_id}", tag = "albums",
    params(("smart_album_id" = SmartAlbumId, Path)),
    request_body = UpdateSmartAlbumRequest,
    responses(
        (status = 200, body = SmartAlbum),
        (status = 400, body = ErrorBody, description = "Invalid name or rule, nothing to change"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere (stale revision) or name taken"),
    ),
    security(("session" = [])))]
pub async fn update_smart_album(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<SmartAlbumId>,
    ApiJson(request): ApiJson<UpdateSmartAlbumRequest>,
) -> ApiResult<Json<SmartAlbum>> {
    Ok(Json(
        state
            .app
            .update_smart_album(album, request.revision, request.name.as_deref(), request.rule)
            .await?,
    ))
}

/// Deletes a smart album. Media are not affected.
#[utoipa::path(delete, path = "/api/v1/smart-albums/{smart_album_id}", tag = "albums",
    params(("smart_album_id" = SmartAlbumId, Path), RevisionQuery),
    responses(
        (status = 204),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere (stale revision)"),
    ),
    security(("session" = [])))]
pub async fn delete_smart_album(
    State(state): State<ApiState>,
    ApiPath(album): ApiPath<SmartAlbumId>,
    ApiQuery(query): ApiQuery<RevisionQuery>,
) -> ApiResult<StatusCode> {
    state.app.delete_smart_album(album, query.revision).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Counts the media a rule matches now, without saving it.
#[utoipa::path(post, path = "/api/v1/libraries/{library_id}/smart-albums/preview", tag = "albums",
    params(("library_id" = LibraryId, Path)),
    request_body = SmartRule,
    responses(
        (status = 200, body = RuleMatch),
        (status = 400, body = ErrorBody, description = "Invalid rule"),
        (status = 404, body = ErrorBody, description = "Unknown library or storage root"),
    ),
    security(("session" = [])))]
pub async fn preview_smart_rule(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiJson(rule): ApiJson<SmartRule>,
) -> ApiResult<Json<RuleMatch>> {
    Ok(Json(state.app.preview_rule(library, rule, me.actor.user().ok()).await?))
}

/// Cameras, lenses and formats present in a library, most frequent first, for
/// choosing smart album criteria.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/facets", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Facets), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn facets(State(state): State<ApiState>, ApiPath(library): ApiPath<LibraryId>) -> ApiResult<Json<Facets>> {
    Ok(Json(state.app.facets(library).await?))
}

/// Tags of a library with the number of media carrying each one directly.
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/tags", tag = "assets",
    params(("library_id" = LibraryId, Path)),
    responses((status = 200, body = Vec<TagCount>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_tags(
    State(state): State<ApiState>,
    ApiPath(library): ApiPath<LibraryId>,
) -> ApiResult<Json<Vec<TagCount>>> {
    Ok(Json(state.app.list_tags(library).await?))
}

/// Days with media and their counts, in the timeline order: group headers,
/// scroll height and positions for random access (`day` + `offset`).
#[utoipa::path(get, path = "/api/v1/libraries/{library_id}/timeline", tag = "assets",
    params(("library_id" = LibraryId, Path), TimelineQuery),
    responses(
        (status = 200, body = Timeline),
        (status = 400, body = ErrorBody, description = "Invalid folder path, or path without folder"),
        (status = 404, body = ErrorBody, description = "Unknown library, or folder not in this library"),
    ),
    security(("session" = [])))]
pub async fn timeline(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(library): ApiPath<LibraryId>,
    ApiQuery(query): ApiQuery<TimelineQuery>,
) -> ApiResult<Json<Timeline>> {
    let filter = state.app.filter_for(me.actor, query.into_filter()?);
    Ok(Json(state.app.timeline(library, filter).await?))
}

/// The real subfolder structure of a referenced folder, as far as it contains
/// media. Depth-first order; `path` is relative to the referenced folder.
#[utoipa::path(get, path = "/api/v1/folders/{folder_id}/tree", tag = "libraries",
    params(("folder_id" = StorageRootId, Path)),
    responses((status = 200, body = Vec<FolderNode>), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn folder_tree(
    State(state): State<ApiState>,
    ApiPath(folder): ApiPath<StorageRootId>,
) -> ApiResult<Json<Vec<FolderNode>>> {
    Ok(Json(state.app.folder_tree(folder).await?))
}

#[utoipa::path(get, path = "/api/v1/assets/{asset_id}", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    responses((status = 200, body = AssetDetail), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_asset(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(asset): ApiPath<AssetId>,
) -> ApiResult<Json<AssetDetail>> {
    let mut detail = state.app.get_asset(asset).await?;
    state
        .app
        .with_personal_marks(me.actor, std::slice::from_mut(&mut detail.summary))
        .await?;
    Ok(Json(detail))
}

/// Binary image data.
#[derive(ToSchema)]
#[schema(value_type = String, format = Binary)]
pub struct ImageBytes(pub Vec<u8>);

/// Which picture a thumbnail or preview shows.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DerivativeQuery {
    /// Show the original even when the photo is edited (default false).
    #[serde(default)]
    pub original: bool,
    /// The asset's `edit` token; only makes the URL change with the edit.
    #[serde(default)]
    pub e: Option<String>,
}

/// JPEG thumbnail (longer edge at most 320 px, orientation applied, the edit
/// shown unless `original`), rendered on first request and cached as a
/// regenerable derivative.
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/thumbnail", tag = "assets",
    params(("asset_id" = AssetId, Path), DerivativeQuery),
    responses(
        (status = 200, content_type = "image/jpeg", body = ImageBytes),
        (status = 304, description = "Not modified (matching If-None-Match)"),
        (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "The original cannot be decoded"),
        (status = 503, body = ErrorBody, description = "No reachable copy or a media tool is missing"),
    ),
    security(("session" = [])))]
pub async fn thumbnail(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    ApiQuery(query): ApiQuery<DerivativeQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    serve_derivative(state.app.thumbnail(asset, query.original).await?, &headers).await
}

/// JPEG preview for the viewer (longer edge at most 2048 px, orientation
/// applied, the edit shown unless `original`), cached like thumbnails.
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/preview", tag = "assets",
    params(("asset_id" = AssetId, Path), DerivativeQuery),
    responses(
        (status = 200, content_type = "image/jpeg", body = ImageBytes),
        (status = 304, description = "Not modified (matching If-None-Match)"),
        (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "The original cannot be decoded"),
        (status = 503, body = ErrorBody, description = "No reachable copy or a media tool is missing"),
    ),
    security(("session" = [])))]
pub async fn preview(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    ApiQuery(query): ApiQuery<DerivativeQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    serve_derivative(state.app.preview(asset, query.original).await?, &headers).await
}

/// Serves a cached JPEG derivative with a content-derived validator.
pub(crate) async fn serve_derivative(path: std::path::PathBuf, headers: &HeaderMap) -> ApiResult<Response> {
    // The cache file name is "<sha256>-<edge>-c2.jpg": a content-derived validator.
    let etag = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| format!("\"{s}\""))
        .and_then(|s| HeaderValue::from_str(&s).ok());
    let cache_control = HeaderValue::from_static("private, max-age=300, must-revalidate");

    if let Some(etag) = &etag
        && headers
            .get(header::IF_NONE_MATCH)
            .is_some_and(|v| v.as_bytes() == etag.as_bytes())
    {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        response.headers_mut().insert(header::ETAG, etag.clone());
        response.headers_mut().insert(header::CACHE_CONTROL, cache_control);
        return Ok(response);
    }

    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| ApiError::from(imgstow_application::AppError::internal(e)))?;
    let mut response = bytes.into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(header::CACHE_CONTROL, cache_control);
    if let Some(etag) = etag {
        h.insert(header::ETAG, etag);
    }
    Ok(response)
}

/// A recipe to preview on one photo.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditPreviewRequest {
    pub recipe: imgstow_domain::EditRecipe,
    /// Longer edge of the decoded picture before cropping, 64 … 2048
    /// (default 1280).
    #[serde(default)]
    pub max_edge: Option<u32>,
}

/// Renders the photo with an edit recipe applied (EDIT-01) for the editor's
/// live view. Nothing is stored; the original is only read.
#[utoipa::path(post, path = "/api/v1/assets/{asset_id}/edit-preview", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    request_body = EditPreviewRequest,
    responses(
        (status = 200, content_type = "image/jpeg", body = ImageBytes),
        (status = 400, body = ErrorBody, description = "Invalid recipe or size"),
        (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "A video, or the original cannot be decoded"),
        (status = 503, body = ErrorBody, description = "No reachable copy or a media tool is missing"),
    ),
    security(("session" = [])))]
pub async fn edit_preview(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    ApiJson(body): ApiJson<EditPreviewRequest>,
) -> ApiResult<Response> {
    let bytes = state
        .app
        .edit_preview(asset, &body.recipe, body.max_edge.unwrap_or(1280))
        .await?;
    let mut response = bytes.into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// The original of a video for playback (MP4, MOV, WebM), with byte ranges so
/// the player can seek. Other formats answer 422.
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/video", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, content_type = "video/mp4", body = ImageBytes),
        (status = 206, description = "The requested byte range"),
        (status = 404, body = ErrorBody),
        (status = 416, description = "The range is outside the file"),
        (status = 422, body = ErrorBody, description = "Not a video the viewer can play"),
        (status = 503, body = ErrorBody, description = "No reachable copy"),
    ),
    security(("session" = [])))]
pub async fn video(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_video(state.app.playable_video(asset).await?, &headers).await
}

/// Streams a video file with byte ranges so the player can seek.
pub(crate) async fn stream_video(
    video: imgstow_application::thumbnails::PlayableVideo,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let size = video.size;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|v| byte_range(v, size));
    let (status, start, len) = match range {
        None => (StatusCode::OK, 0, size),
        Some(Some((start, end))) => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        Some(None) => {
            let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(response);
        }
    };
    let internal = |e: std::io::Error| ApiError::from(imgstow_application::AppError::internal(e));
    let mut file = tokio::fs::File::open(&video.path).await.map_err(internal)?;
    file.seek(std::io::SeekFrom::Start(start)).await.map_err(internal)?;
    let stream = tokio_util::io::ReaderStream::new(file.take(len));
    let mut response = (status, axum::body::Body::from_stream(stream)).into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(video.content_type));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{}/{size}", start + len - 1))
    {
        h.insert(header::CONTENT_RANGE, v);
    }
    Ok(response)
}

/// A single byte range (`bytes=a-b`, `bytes=a-`, `bytes=-n`) as inclusive
/// bounds within `size`; `None` when it cannot be satisfied. Several ranges are
/// answered with the first one.
pub fn byte_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (from, to) = spec.split_once('-')?;
    if size == 0 {
        return None;
    }
    let (start, end) = if from.is_empty() {
        let n: u64 = to.parse().ok()?;
        if n == 0 {
            return None;
        }
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = from.parse().ok()?;
        let end = if to.is_empty() {
            size - 1
        } else {
            to.parse::<u64>().ok()?.min(size - 1)
        };
        (start, end)
    };
    (start <= end && start < size).then_some((start, end))
}

/// Unknown `/api/...` path.
pub async fn api_not_found() -> ApiError {
    ApiError::not_found("no such API endpoint")
}

#[cfg(test)]
mod range_tests {
    use super::byte_range;

    #[test]
    fn byte_ranges_follow_rfc_9110() {
        assert_eq!(byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(byte_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(byte_range("bytes=-5000", 1000), Some((0, 999)));
        assert_eq!(byte_range("bytes=500-99999", 1000), Some((500, 999)));
        assert_eq!(byte_range("bytes=0-0,5-9", 1000), Some((0, 0)));
        for bad in [
            "bytes=1000-",
            "bytes=5-1",
            "bytes=-0",
            "items=0-1",
            "bytes=a-b",
            "bytes=",
        ] {
            assert_eq!(byte_range(bad, 1000), None, "{bad}");
        }
        assert_eq!(byte_range("bytes=0-", 0), None);
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct VideoPreviewQuery {
    /// Start again after a failed conversion (default false).
    #[serde(default)]
    pub retry: bool,
}

/// State of the converted preview of a video (VID-01.1, ADR 0042).
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/video-preview", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, body = VideoPreviewState),
        (status = 400, body = ErrorBody, description = "Not a video"),
        (status = 404, body = ErrorBody),
        (status = 503, body = ErrorBody, description = "No reachable copy"),
    ),
    security(("session" = [])))]
pub async fn video_preview(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
) -> ApiResult<Json<VideoPreviewState>> {
    Ok(Json(state.app.video_preview(asset).await?))
}

/// Starts converting a video into a playable preview (WebM with VP9 and
/// Opus) in the background, unless it is ready, running or failed. One
/// conversion runs at a time; the others wait.
#[utoipa::path(post, path = "/api/v1/assets/{asset_id}/video-preview", tag = "assets",
    params(("asset_id" = AssetId, Path), VideoPreviewQuery),
    responses(
        (status = 200, body = VideoPreviewState),
        (status = 400, body = ErrorBody, description = "Not a video"),
        (status = 404, body = ErrorBody),
        (status = 503, body = ErrorBody, description = "No reachable copy"),
    ),
    security(("session" = [])))]
pub async fn start_video_preview(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    ApiQuery(query): ApiQuery<VideoPreviewQuery>,
) -> ApiResult<Json<VideoPreviewState>> {
    Ok(Json(state.app.start_video_preview(asset, query.retry).await?))
}

/// Stops a queued or running conversion; nothing is kept.
#[utoipa::path(delete, path = "/api/v1/assets/{asset_id}/video-preview", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, body = VideoPreviewState),
        (status = 400, body = ErrorBody, description = "Not a video"),
        (status = 404, body = ErrorBody),
    ),
    security(("session" = [])))]
pub async fn cancel_video_preview(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
) -> ApiResult<Json<VideoPreviewState>> {
    Ok(Json(state.app.cancel_video_preview(asset).await?))
}

/// The converted preview (WebM) with byte ranges, once it is ready.
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/video-preview/file", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, content_type = "video/webm", body = ImageBytes),
        (status = 206, description = "The requested byte range"),
        (status = 404, body = ErrorBody, description = "Not converted yet"),
        (status = 416, description = "The range is outside the file"),
    ),
    security(("session" = [])))]
pub async fn video_preview_file(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_video(state.app.video_preview_file(asset).await?, &headers).await
}

/// The short video inside a Motion Photo (MP4, ADR 0045) with byte ranges,
/// taken out of the JPEG into the cache when first asked; the photo is only
/// read.
#[utoipa::path(get, path = "/api/v1/assets/{asset_id}/motion-video", tag = "assets",
    params(("asset_id" = AssetId, Path)),
    responses(
        (status = 200, content_type = "video/mp4", body = ImageBytes),
        (status = 206, description = "The requested byte range"),
        (status = 404, body = ErrorBody, description = "Not a Motion Photo"),
        (status = 422, body = ErrorBody, description = "The photo no longer holds the video it announces"),
        (status = 416, description = "The range is outside the file"),
    ),
    security(("session" = [])))]
pub async fn motion_video(
    State(state): State<ApiState>,
    ApiPath(asset): ApiPath<AssetId>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_video(state.app.motion_video_file(asset).await?, &headers).await
}

// ----- backups -----------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct BackupRequest {
    /// Folder on the machine of the service, allowed by its folder policy;
    /// the backup goes into a new folder inside it.
    pub target: String,
}

/// Writes a backup of the whole catalog (all libraries, accounts and
/// settings, without credentials and sessions) into a new folder (ADR 0061).
/// Administrators of the server only.
#[utoipa::path(post, path = "/api/v1/backups", tag = "system",
    request_body = BackupRequest,
    responses(
        (status = 201, body = imgstow_application::backup::BackupReport),
        (status = 400, body = ErrorBody, description = "The folder cannot be written"),
        (status = 403, body = ErrorBody, description = "Not an administrator, or the folder is not allowed"),
    ),
    security(("session" = [])))]
pub async fn create_backup(
    State(state): State<ApiState>,
    ApiJson(request): ApiJson<BackupRequest>,
) -> ApiResult<(StatusCode, Json<imgstow_application::backup::BackupReport>)> {
    Ok((
        StatusCode::CREATED,
        Json(state.app.create_backup(&request.target).await?),
    ))
}

/// Replaces the credentials of an S3 storage (ADR 0061): a restored catalog
/// has none, and keys get rotated. They are checked by listing the objects,
/// then kept in the secret store beside the catalog; never returned.
#[utoipa::path(put, path = "/api/v1/folders/{folder_id}/s3-credentials", tag = "libraries",
    params(("folder_id" = StorageRootId, Path)),
    request_body = imgstow_application::s3::S3CredentialsRequest,
    responses(
        (status = 200, body = StorageRoot),
        (status = 400, body = ErrorBody, description = "Not an S3 storage, or invalid credentials"),
        (status = 404, body = ErrorBody),
        (status = 503, body = ErrorBody, description = "The bucket cannot be reached or listed with these credentials"),
    ),
    security(("session" = [])))]
pub async fn set_s3_credentials(
    State(state): State<ApiState>,
    ApiPath(folder): ApiPath<StorageRootId>,
    ApiJson(request): ApiJson<imgstow_application::s3::S3CredentialsRequest>,
) -> ApiResult<Json<StorageRoot>> {
    Ok(Json(state.app.set_s3_credentials(folder, request).await?))
}
