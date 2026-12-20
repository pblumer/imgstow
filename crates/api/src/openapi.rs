//! OpenAPI document of `/api/v1`. The committed copy in `docs/api/openapi.json`
//! is checked against this definition by a test (schema drift).

use crate::error::{ErrorBody, ErrorDetail};
use crate::routes::{self, *};
use imgstow_application::apply_export::{ApplyExportSummary, ApplyMode};
use imgstow_application::model::{
    Album, AlbumItemsResult, AlbumKind, AssetDetail, AssetLocationView, AssetPage, AssetSummary, AssetVersion,
    BatchUpdateResult, DayCount, FolderNode, IssueSeverity, Job, JobItemIssue, JobKind, KindFilter, Library,
    ProviderKind, StorageRoot, TagCount, Timeline, TimelineOrder, ToolStatus,
};
use imgstow_application::model::{
    CameraCount, DuplicateDecision, DuplicateGroup, DuplicatePage, DuplicateResolution, DuplicateSummary, Export,
    ExportKind, ExportStatus, Facets, FormatCount, Import, ImportAction, ImportItem, ImportItemState, ImportLayout,
    ImportSourceCount, ImportStatus, ImportSummary, LocationRule, OnlineRule, RuleMatch, SimilarGroup, SimilarLevel,
    SimilarPage, SimilarProgress, SimilarSummary, SmartAlbum, SmartRule, TrashResult, ValueCount,
};
use imgstow_application::model::{MapCluster, MapSettings, MapTiles, MapView};
use imgstow_application::photo_export::{PhotoEncoding, PhotoExportItem, PhotoExportRequest, PhotoFormat};
use imgstow_domain::{Flag, MediaFormat};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, SecurityScheme};
use utoipa::{Modify, OpenApi};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "imgstow API",
        description = "Local and self-hosted HTTP API of imgstow. State-changing requests need the \
            header `X-Imgstow-Request: 1`; all endpoints except health and session need the session cookie.",
    ),
    paths(
        routes::health,
        routes::session_state,
        routes::login,
        routes::logout,
        routes::system,
        routes::metrics,
        routes::list_libraries,
        routes::create_library,
        routes::list_folders,
        routes::add_folder,
        routes::add_managed_folder,
        routes::add_s3_root,
        routes::create_import,
        routes::list_imports,
        routes::get_import,
        routes::import_items,
        routes::start_import,
        routes::discard_import,
        routes::create_export,
        routes::create_photo_export,
        routes::create_video_export,
        routes::video_formats,
        routes::list_exports,
        routes::preview_apply_export,
        routes::apply_export,
        routes::get_export,
        routes::folder_tree,
        routes::start_scan,
        routes::list_jobs,
        routes::library_events,
        routes::get_job,
        routes::cancel_job,
        routes::pause_job,
        routes::resume_job,
        routes::set_scan_filter,
        routes::set_auto_scan,
        routes::job_issues,
        routes::list_assets,
        routes::timeline,
        routes::change_assets,
        routes::list_tags,
        routes::list_albums,
        routes::create_album,
        routes::update_album,
        routes::delete_album,
        routes::change_album_items,
        routes::reorder_album,
        routes::update_library,
        routes::trash_assets,
        routes::restore_assets,
        routes::purge_assets,
        routes::empty_trash,
        routes::purge_preview,
        routes::file_deletions,
        crate::edits::list_edits,
        crate::edits::create_edit,
        crate::edits::save_edit,
        crate::edits::step_edit,
        crate::edits::rename_edit,
        crate::edits::delete_edit,
        crate::edits::edit_history,
        crate::presets::list_presets,
        crate::presets::create_preset,
        crate::presets::update_preset,
        crate::presets::delete_preset,
        crate::presets::export_preset,
        crate::presets::import_preset,
        crate::presets::apply_preset,
        crate::uploads::create_upload,
        crate::uploads::get_upload,
        crate::uploads::put_upload_file,
        crate::uploads::import_upload,
        crate::uploads::discard_upload,
        routes::start_integrity_check,
        routes::integrity_report,
        routes::duplicate_summary,
        routes::duplicate_groups,
        routes::resolve_duplicates,
        routes::ignore_duplicates,
        routes::map_settings,
        routes::set_map_settings,
        routes::map,
        routes::similar_summary,
        routes::similar_groups,
        routes::ignore_similar,
        routes::list_smart_albums,
        routes::create_smart_album,
        routes::update_smart_album,
        routes::delete_smart_album,
        routes::preview_smart_rule,
        routes::facets,
        routes::get_asset,
        routes::thumbnail,
        routes::preview,
        routes::video,
        routes::video_preview,
        routes::start_video_preview,
        routes::cancel_video_preview,
        routes::video_preview_file,
        routes::motion_video,
        routes::edit_preview,
    ),
    components(schemas(
        ErrorBody, ErrorDetail, Health, SessionState, LoginRequest, SystemInfo, FolderPolicyKind, ToolStatus,
        imgstow_application::metrics::MetricsReport, imgstow_application::metrics::Limits, imgstow_application::metrics::Timing,
        imgstow_application::metrics::ThumbnailMetrics, imgstow_application::metrics::CacheMetrics,
        Library, CreateLibrary, AddFolder, StorageRoot, imgstow_application::s3::S3RootRequest, imgstow_application::s3::S3Connection, imgstow_domain::ScanFilter, routes::AutoScanRequest, routes::PurgeRequest, routes::PurgePreviewRequest,
        imgstow_application::model::PurgePreview, imgstow_application::model::FileDeletionEntry, imgstow_application::upload::Upload, imgstow_application::upload::UploadedFile, crate::uploads::CreateUpload, crate::uploads::ImportUpload, imgstow_application::model::IntegrityReport, imgstow_application::model::IntegrityFinding, imgstow_application::model::FindingCount, imgstow_application::model::FindingKind, routes::IntegrityCheckRequest, FolderNode, ProviderKind, Job, JobKind, JobItemIssue, IssueSeverity,
        AssetPage, AssetSummary, AssetDetail, AssetLocationView, Timeline, DayCount, TimelineOrder, KindFilter,
        AssetChangeRequest, AssetVersion, BatchUpdateResult, TagCount, Flag,
        Album, AlbumKind, AlbumItemsResult, CreateAlbumRequest, UpdateAlbumRequest, AlbumItemsRequest, AlbumOrderRequest,
        SmartAlbum, SmartRule, LocationRule, OnlineRule, RuleMatch, CreateSmartAlbumRequest, UpdateSmartAlbumRequest,
        Facets, CameraCount, ValueCount, FormatCount, ImportSourceCount, MediaFormat,
        TrashRequest, TrashResult, UpdateLibraryRequest,
        DuplicateSummary, DuplicateGroup, DuplicatePage, DuplicateDecision, DuplicateResolution,
        ResolveDuplicatesRequest, IgnoreDuplicatesRequest,
        MapCluster, MapView, MapTiles, MapSettings,
        SimilarLevel, SimilarProgress, SimilarSummary, SimilarGroup, SimilarPage, IgnoreSimilarRequest,
        CreateExport, Export, ExportKind, ExportStatus, PhotoExportRequest, PhotoExportItem, PhotoEncoding, PhotoFormat, PreviewApplyExport, ApplyExport, ApplyExportSummary, ApplyMode,
        CreateImport, Import, ImportSummary, ImportItem, ImportLayout, ImportStatus, ImportAction, ImportItemState,
    )),
    modifiers(&SessionCookie),
    tags(
        (name = "system", description = "Health, version and media tools"),
        (name = "session", description = "Sign-in with the access key"),
        (name = "libraries", description = "Libraries, referenced and managed folders"),
        (name = "jobs", description = "Scans and other background jobs"),
        (name = "assets", description = "Timeline, details and thumbnails"),
        (name = "albums", description = "Albums, album folders and smart albums"),
        (name = "edits", description = "Edit variants of photos with undo and redo, and edit presets (EDIT-01)"),
        (name = "imports", description = "Imports into managed folders (plan, copy, journal)"),
        (name = "exports", description = "Metadata exports (JSON, CSV, XMP sidecars, manifest)"),
    )
)]
pub struct ApiDoc;

struct SessionCookie;

impl Modify for SessionCookie {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(crate::security::SESSION_COOKIE))),
        );
    }
}
