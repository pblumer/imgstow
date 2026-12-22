//! HTTP/JSON API (`/api/v1`) and the embedded web UI.
//!
//! The same router serves the desktop app (embedded, loopback, random port) and
//! the headless server. Hosts create an [`App`], a [`SecurityConfig`] and call
//! [`router`].

pub mod accounts;
pub mod authz;
pub mod edits;
pub mod error;
pub mod members;
pub mod offline;
pub mod openapi;
pub mod presets;
pub mod request_limit;
pub mod routes;
pub mod security;
pub mod share;
pub mod transfers;
pub mod uploads;
mod web;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{any, get, patch, post, put};
use imgstow_application::App;
use std::sync::Arc;

pub use openapi::ApiDoc;
pub use request_limit::RequestLimit;
pub use security::{AccessKey, AuthMode, PublicAddress, SecurityConfig, Sessions};

/// Largest accepted JSON request body.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Largest batch change body (5000 media with revisions, tags).
pub const MAX_BATCH_BODY_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
pub struct ApiState {
    pub app: App,
    pub sessions: Arc<Sessions>,
}

/// Builds the complete router: `/api/v1/...` plus the web UI for all other paths.
pub fn router(app: App, security: SecurityConfig) -> Router {
    let sessions = Arc::new(Sessions::new(security).with_app(app.clone()));
    let state = ApiState {
        app,
        sessions: sessions.clone(),
    };

    let protected = Router::new()
        .route("/system", get(routes::system))
        .route("/system/metrics", get(routes::metrics))
        .route("/account", get(accounts::get_account))
        .route("/account/password", put(accounts::change_password))
        .route("/account/sessions", get(accounts::list_account_sessions))
        .route(
            "/account/sessions/{session_id}",
            axum::routing::delete(accounts::revoke_account_session),
        )
        .route("/users", get(accounts::list_users).post(accounts::create_user))
        .route("/users/{user_id}", patch(accounts::update_user))
        .route("/users/{user_id}/password", put(accounts::reset_user_password))
        .route(
            "/users/{user_id}/sessions",
            axum::routing::delete(accounts::revoke_user_sessions),
        )
        .route("/libraries", get(routes::list_libraries).post(routes::create_library))
        .route("/libraries/{library_id}", patch(routes::update_library))
        .route(
            "/libraries/{library_id}/members",
            get(members::list_members).put(members::set_member),
        )
        .route(
            "/libraries/{library_id}/members/{user_id}",
            axum::routing::delete(members::remove_member),
        )
        .route(
            "/libraries/{library_id}/trash",
            post(routes::trash_assets).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route(
            "/libraries/{library_id}/trash/restore",
            post(routes::restore_assets).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route(
            "/libraries/{library_id}/trash/purge",
            post(routes::purge_assets).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route("/libraries/{library_id}/trash/empty", post(routes::empty_trash))
        .route("/libraries/{library_id}/file-deletions", get(routes::file_deletions))
        .route("/libraries/{library_id}/uploads", post(uploads::create_upload))
        .route(
            "/uploads/{upload_id}",
            get(uploads::get_upload).delete(uploads::discard_upload),
        )
        // Files are streamed to disk; the size limit is the upload's own.
        .route(
            "/uploads/{upload_id}/files/{name}",
            axum::routing::put(uploads::put_upload_file).layer(DefaultBodyLimit::disable()),
        )
        .route("/uploads/{upload_id}/import", post(uploads::import_upload))
        .route(
            "/libraries/{library_id}/integrity-checks",
            post(routes::start_integrity_check),
        )
        .route("/jobs/{job_id}/integrity-report", get(routes::integrity_report))
        .route(
            "/libraries/{library_id}/trash/purge-preview",
            post(routes::purge_preview).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route("/settings/map", get(routes::map_settings).put(routes::set_map_settings))
        .route("/backups", axum::routing::post(routes::create_backup))
        .route("/libraries/{library_id}/map", get(routes::map))
        .route("/libraries/{library_id}/similar", get(routes::similar_groups))
        .route("/libraries/{library_id}/similar/summary", get(routes::similar_summary))
        .route("/libraries/{library_id}/similar/ignore", post(routes::ignore_similar))
        .route("/libraries/{library_id}/duplicates", get(routes::duplicate_groups))
        .route(
            "/libraries/{library_id}/duplicates/summary",
            get(routes::duplicate_summary),
        )
        .route(
            "/libraries/{library_id}/duplicates/resolve",
            post(routes::resolve_duplicates),
        )
        .route(
            "/libraries/{library_id}/duplicates/ignore",
            post(routes::ignore_duplicates),
        )
        .route(
            "/libraries/{library_id}/folders",
            get(routes::list_folders).post(routes::add_folder),
        )
        .route("/libraries/{library_id}/jobs", get(routes::list_jobs))
        .route("/libraries/{library_id}/events", get(routes::library_events))
        .route("/libraries/{library_id}/assets", get(routes::list_assets))
        .route("/libraries/{library_id}/timeline", get(routes::timeline))
        .route(
            "/libraries/{library_id}/assets/changes",
            post(routes::change_assets).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route("/libraries/{library_id}/tags", get(routes::list_tags))
        .route(
            "/libraries/{library_id}/albums",
            get(routes::list_albums).post(routes::create_album),
        )
        .route(
            "/albums/{album_id}",
            patch(routes::update_album).delete(routes::delete_album),
        )
        .route(
            "/albums/{album_id}/items",
            post(routes::change_album_items).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route(
            "/albums/{album_id}/order",
            post(routes::reorder_album).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route(
            "/libraries/{library_id}/smart-albums",
            get(routes::list_smart_albums).post(routes::create_smart_album),
        )
        .route(
            "/libraries/{library_id}/smart-albums/preview",
            post(routes::preview_smart_rule),
        )
        .route("/libraries/{library_id}/facets", get(routes::facets))
        .route(
            "/smart-albums/{smart_album_id}",
            patch(routes::update_smart_album).delete(routes::delete_smart_album),
        )
        .route("/folders/{folder_id}/scans", post(routes::start_scan))
        .route(
            "/libraries/{library_id}/managed-folders",
            post(routes::add_managed_folder),
        )
        .route("/libraries/{library_id}/s3-roots", post(routes::add_s3_root))
        .route(
            "/libraries/{library_id}/provided-storage",
            post(routes::add_provided_storage),
        )
        .route(
            "/libraries/{library_id}/imports",
            get(routes::list_imports).post(routes::create_import),
        )
        .route(
            "/libraries/{library_id}/exports",
            get(routes::list_exports).post(routes::create_export),
        )
        .route(
            "/libraries/{library_id}/photo-exports",
            post(routes::create_photo_export),
        )
        .route(
            "/libraries/{library_id}/video-exports",
            post(routes::create_video_export),
        )
        .route("/video-formats", get(routes::video_formats))
        .route(
            "/libraries/{library_id}/export-applications/preview",
            post(routes::preview_apply_export),
        )
        .route(
            "/libraries/{library_id}/export-applications",
            post(routes::apply_export),
        )
        .route("/exports/{export_id}", get(routes::get_export))
        .route("/imports/{import_id}", get(routes::get_import))
        .route("/imports/{import_id}/items", get(routes::import_items))
        .route("/imports/{import_id}/start", post(routes::start_import))
        .route("/imports/{import_id}/discard", post(routes::discard_import))
        .route(
            "/libraries/{library_id}/transfers",
            get(transfers::list_transfers).post(transfers::create_transfer),
        )
        .route("/transfers/{transfer_id}", get(transfers::get_transfer))
        .route("/transfers/{transfer_id}/start", post(transfers::start_transfer))
        .route("/transfers/{transfer_id}/discard", post(transfers::discard_transfer))
        .route("/libraries/{library_id}/offline", get(offline::offline_status))
        .route("/libraries/{library_id}/offline/pins", post(offline::pin_offline))
        .route("/libraries/{library_id}/offline/sync", post(offline::sync_offline))
        .route("/libraries/{library_id}/storage-usage", get(offline::storage_usage))
        .route("/folders/{folder_id}/tree", get(routes::folder_tree))
        .route("/jobs/{job_id}", get(routes::get_job))
        .route("/jobs/{job_id}/cancel", post(routes::cancel_job))
        .route("/jobs/{job_id}/pause", post(routes::pause_job))
        .route("/jobs/{job_id}/resume", post(routes::resume_job))
        .route("/folders/{folder_id}/scan-filter", put(routes::set_scan_filter))
        .route("/folders/{folder_id}/auto-scan", put(routes::set_auto_scan))
        .route("/folders/{folder_id}/s3-credentials", put(routes::set_s3_credentials))
        .route("/jobs/{job_id}/issues", get(routes::job_issues))
        .route("/assets/{asset_id}", get(routes::get_asset))
        .route("/assets/{asset_id}/thumbnail", get(routes::thumbnail))
        .route("/assets/{asset_id}/preview", get(routes::preview))
        .route("/assets/{asset_id}/video", get(routes::video))
        .route(
            "/assets/{asset_id}/video-preview",
            get(routes::video_preview)
                .post(routes::start_video_preview)
                .delete(routes::cancel_video_preview),
        )
        .route("/assets/{asset_id}/video-preview/file", get(routes::video_preview_file))
        .route("/assets/{asset_id}/motion-video", get(routes::motion_video))
        .route("/assets/{asset_id}/edit-preview", post(routes::edit_preview))
        .route(
            "/assets/{asset_id}/edits",
            get(edits::list_edits).post(edits::create_edit),
        )
        .route(
            "/edits/{variant_id}",
            axum::routing::patch(edits::rename_edit).delete(edits::delete_edit),
        )
        .route("/edits/{variant_id}/recipe", axum::routing::put(edits::save_edit))
        .route("/edits/{variant_id}/steps", post(edits::step_edit))
        .route("/edits/{variant_id}/history", get(edits::edit_history))
        .route("/edit-presets", get(presets::list_presets).post(presets::create_preset))
        .route("/edit-presets/import", post(presets::import_preset))
        .route(
            "/edit-presets/{preset_id}",
            axum::routing::patch(presets::update_preset).delete(presets::delete_preset),
        )
        .route("/edit-presets/{preset_id}/file", get(presets::export_preset))
        .route(
            "/libraries/{library_id}/edit-presets/{preset_id}/apply",
            post(presets::apply_preset).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route(
            "/albums/{album_id}/share-links",
            get(share::album_links).post(share::create_link),
        )
        .route("/libraries/{library_id}/share-links", get(share::library_links))
        .route(
            "/share-links/{share_link_id}",
            axum::routing::delete(share::revoke_link),
        )
        // Inner layer: the route's access rule (ADR 0055); outer: the session.
        .route_layer(middleware::from_fn_with_state(state.app.clone(), authz::authorize))
        .route_layer(middleware::from_fn_with_state(
            sessions.clone(),
            security::require_session,
        ));

    let api = Router::new()
        .route("/health", get(routes::health))
        .route(
            "/session",
            get(accounts::session_state)
                .post(accounts::login)
                .delete(accounts::logout),
        )
        .route("/setup", post(accounts::setup))
        // Visitors of share links: their own cookie, checked per request.
        .route("/shared/session", post(share::open_link).delete(share::close_link))
        .route("/shared/album", get(share::shared_album))
        .route("/shared/items", get(share::shared_items))
        .route("/shared/assets/{asset_id}/thumbnail", get(share::shared_thumbnail))
        .route("/shared/assets/{asset_id}/preview", get(share::shared_preview))
        .route("/shared/assets/{asset_id}/download", get(share::shared_download))
        .route(
            "/shared/assets/{asset_id}/video-preview",
            get(share::shared_video_state).post(share::shared_video_start),
        )
        .route(
            "/shared/assets/{asset_id}/video-preview/file",
            get(share::shared_video_file),
        )
        .merge(protected)
        .fallback(routes::api_not_found);

    Router::new()
        .nest("/api/v1", api)
        .route("/api", any(routes::api_not_found))
        .route("/api/{*rest}", any(routes::api_not_found))
        .fallback(web::serve)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(sessions, security::guard))
        .with_state(state)
}
