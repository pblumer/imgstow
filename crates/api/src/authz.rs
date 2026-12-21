//! Who may call which route (IAM-01.3, ADR 0055).
//!
//! Every protected route has exactly one rule in [`RULES`]. The middleware
//! [`authorize`] runs after the session check and before the handler: it
//! finds the rule of the matched route, resolves the library of the resource
//! in the path and checks the account's role there. A route without a rule
//! is refused, so a new route cannot be reached by accident before it has
//! one; a test checks that every documented operation has a rule.

use crate::error::ApiError;
use crate::security::Identity;
use axum::extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State};
use axum::http::Method;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use imgstow_application::App;
use imgstow_application::access::{Permission, Resource};
use imgstow_application::accounts::Actor;

/// What a route needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Any signed-in account. Used for the own account and for routes that
    /// check rights themselves or concern no library (the library list,
    /// creating a library, edit presets, media tool information).
    SignedIn,
    /// An administrator of the server (server-wide settings).
    ServerAdmin,
    /// A right in the library of the resource named in the path.
    In(Permission),
}

use Permission::*;
use Rule::*;

/// Method, path below `/api/v1` and rule of every protected route.
pub const RULES: &[(&str, &str, Rule)] = &[
    ("GET", "/system", SignedIn),
    ("GET", "/system/metrics", SignedIn),
    ("GET", "/account", SignedIn),
    ("PUT", "/account/password", SignedIn),
    ("GET", "/account/sessions", SignedIn),
    ("DELETE", "/account/sessions/{session_id}", SignedIn),
    // Account management checks the server administrator itself.
    ("GET", "/users", SignedIn),
    ("POST", "/users", SignedIn),
    ("PATCH", "/users/{user_id}", SignedIn),
    ("PUT", "/users/{user_id}/password", SignedIn),
    ("DELETE", "/users/{user_id}/sessions", SignedIn),
    // The list shows only the account's libraries; a new one becomes theirs.
    ("GET", "/libraries", SignedIn),
    ("POST", "/libraries", SignedIn),
    ("PATCH", "/libraries/{library_id}", In(Manage)),
    ("GET", "/libraries/{library_id}/members", In(View)),
    ("PUT", "/libraries/{library_id}/members", In(Manage)),
    // Leaving needs only membership; removing others is checked inside.
    ("DELETE", "/libraries/{library_id}/members/{user_id}", In(View)),
    ("POST", "/libraries/{library_id}/trash", In(Delete)),
    ("POST", "/libraries/{library_id}/trash/restore", In(Delete)),
    ("POST", "/libraries/{library_id}/trash/purge", In(Purge)),
    ("POST", "/libraries/{library_id}/trash/empty", In(Purge)),
    ("POST", "/libraries/{library_id}/trash/purge-preview", In(Purge)),
    ("GET", "/libraries/{library_id}/file-deletions", In(Purge)),
    ("POST", "/libraries/{library_id}/uploads", In(Import)),
    ("GET", "/uploads/{upload_id}", In(Import)),
    ("DELETE", "/uploads/{upload_id}", In(Import)),
    ("PUT", "/uploads/{upload_id}/files/{name}", In(Import)),
    ("POST", "/uploads/{upload_id}/import", In(Import)),
    ("POST", "/libraries/{library_id}/integrity-checks", In(Storage)),
    ("GET", "/jobs/{job_id}/integrity-report", In(Storage)),
    ("GET", "/settings/map", SignedIn),
    ("PUT", "/settings/map", ServerAdmin),
    ("POST", "/backups", ServerAdmin),
    ("GET", "/libraries/{library_id}/map", In(View)),
    ("GET", "/libraries/{library_id}/similar", In(View)),
    ("GET", "/libraries/{library_id}/similar/summary", In(View)),
    ("POST", "/libraries/{library_id}/similar/ignore", In(Change)),
    ("GET", "/libraries/{library_id}/duplicates", In(View)),
    ("GET", "/libraries/{library_id}/duplicates/summary", In(View)),
    ("POST", "/libraries/{library_id}/duplicates/resolve", In(Delete)),
    ("POST", "/libraries/{library_id}/duplicates/ignore", In(Change)),
    ("GET", "/libraries/{library_id}/folders", In(View)),
    ("POST", "/libraries/{library_id}/folders", In(Storage)),
    ("GET", "/libraries/{library_id}/jobs", In(View)),
    ("GET", "/libraries/{library_id}/events", In(View)),
    ("GET", "/libraries/{library_id}/assets", In(View)),
    ("GET", "/libraries/{library_id}/timeline", In(View)),
    // Viewers set their own stars and favourites; the rest is checked inside.
    ("POST", "/libraries/{library_id}/assets/changes", In(View)),
    ("GET", "/libraries/{library_id}/tags", In(View)),
    ("GET", "/libraries/{library_id}/albums", In(View)),
    ("POST", "/libraries/{library_id}/albums", In(Create)),
    ("PATCH", "/albums/{album_id}", In(Change)),
    ("DELETE", "/albums/{album_id}", In(Change)),
    ("POST", "/albums/{album_id}/items", In(Change)),
    ("POST", "/albums/{album_id}/order", In(Change)),
    ("GET", "/libraries/{library_id}/smart-albums", In(View)),
    ("POST", "/libraries/{library_id}/smart-albums", In(Create)),
    ("POST", "/libraries/{library_id}/smart-albums/preview", In(View)),
    ("GET", "/libraries/{library_id}/facets", In(View)),
    ("PATCH", "/smart-albums/{smart_album_id}", In(Change)),
    ("DELETE", "/smart-albums/{smart_album_id}", In(Change)),
    ("POST", "/folders/{folder_id}/scans", In(Change)),
    ("POST", "/libraries/{library_id}/managed-folders", In(Storage)),
    ("POST", "/libraries/{library_id}/s3-roots", In(Storage)),
    ("POST", "/libraries/{library_id}/provided-storage", In(Storage)),
    ("GET", "/libraries/{library_id}/imports", In(Import)),
    ("POST", "/libraries/{library_id}/imports", In(Import)),
    ("GET", "/libraries/{library_id}/exports", In(Download)),
    ("POST", "/libraries/{library_id}/exports", In(Download)),
    ("POST", "/libraries/{library_id}/photo-exports", In(Download)),
    ("POST", "/libraries/{library_id}/video-exports", In(Download)),
    ("GET", "/video-formats", SignedIn),
    (
        "POST",
        "/libraries/{library_id}/export-applications/preview",
        In(Change),
    ),
    ("POST", "/libraries/{library_id}/export-applications", In(Change)),
    ("GET", "/exports/{export_id}", In(Download)),
    ("GET", "/imports/{import_id}", In(Import)),
    ("GET", "/imports/{import_id}/items", In(Import)),
    ("POST", "/imports/{import_id}/start", In(Import)),
    ("POST", "/imports/{import_id}/discard", In(Import)),
    ("GET", "/libraries/{library_id}/transfers", In(Storage)),
    ("POST", "/libraries/{library_id}/transfers", In(Storage)),
    ("GET", "/transfers/{transfer_id}", In(Storage)),
    ("POST", "/transfers/{transfer_id}/start", In(Storage)),
    ("POST", "/transfers/{transfer_id}/discard", In(Storage)),
    ("GET", "/libraries/{library_id}/offline", In(View)),
    ("POST", "/libraries/{library_id}/offline/pins", In(Storage)),
    ("POST", "/libraries/{library_id}/offline/sync", In(Storage)),
    ("GET", "/libraries/{library_id}/storage-usage", In(View)),
    ("GET", "/folders/{folder_id}/tree", In(View)),
    ("GET", "/jobs/{job_id}", In(View)),
    ("POST", "/jobs/{job_id}/cancel", In(Change)),
    ("POST", "/jobs/{job_id}/pause", In(Change)),
    ("POST", "/jobs/{job_id}/resume", In(Change)),
    ("PUT", "/folders/{folder_id}/scan-filter", In(Storage)),
    ("PUT", "/folders/{folder_id}/auto-scan", In(Storage)),
    ("PUT", "/folders/{folder_id}/s3-credentials", In(Storage)),
    ("GET", "/jobs/{job_id}/issues", In(View)),
    ("GET", "/assets/{asset_id}", In(View)),
    ("GET", "/assets/{asset_id}/thumbnail", In(View)),
    ("GET", "/assets/{asset_id}/preview", In(View)),
    ("GET", "/assets/{asset_id}/video", In(View)),
    ("GET", "/assets/{asset_id}/video-preview", In(View)),
    ("POST", "/assets/{asset_id}/video-preview", In(View)),
    ("DELETE", "/assets/{asset_id}/video-preview", In(View)),
    ("GET", "/assets/{asset_id}/video-preview/file", In(View)),
    ("GET", "/assets/{asset_id}/motion-video", In(View)),
    ("POST", "/assets/{asset_id}/edit-preview", In(Change)),
    ("GET", "/assets/{asset_id}/edits", In(View)),
    ("POST", "/assets/{asset_id}/edits", In(Create)),
    ("PATCH", "/edits/{variant_id}", In(Change)),
    ("DELETE", "/edits/{variant_id}", In(Change)),
    ("PUT", "/edits/{variant_id}/recipe", In(Change)),
    ("POST", "/edits/{variant_id}/steps", In(Change)),
    ("GET", "/edits/{variant_id}/history", In(View)),
    // Edit presets hold no media and belong to the server, not a library.
    ("GET", "/edit-presets", SignedIn),
    ("POST", "/edit-presets", SignedIn),
    ("POST", "/edit-presets/import", SignedIn),
    ("PATCH", "/edit-presets/{preset_id}", SignedIn),
    ("DELETE", "/edit-presets/{preset_id}", SignedIn),
    ("GET", "/edit-presets/{preset_id}/file", SignedIn),
    (
        "POST",
        "/libraries/{library_id}/edit-presets/{preset_id}/apply",
        In(Change),
    ),
    ("GET", "/albums/{album_id}/share-links", In(Share)),
    ("POST", "/albums/{album_id}/share-links", In(Share)),
    ("GET", "/libraries/{library_id}/share-links", In(Share)),
    ("DELETE", "/share-links/{share_link_id}", In(Share)),
];

/// The rule of a route (`path` below `/api/v1`, as in the router).
pub fn rule_for(method: &str, path: &str) -> Option<Rule> {
    RULES
        .iter()
        .find(|(m, p, _)| *m == method && *p == path)
        .map(|(_, _, rule)| *rule)
}

/// The resource a path names: the library if the path has one, otherwise
/// the single resource id in it.
fn resource(params: &RawPathParams) -> Result<Option<Resource>, ApiError> {
    let invalid = || {
        ApiError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "invalid_input",
            "the path holds an invalid id",
        )
    };
    let mut found = None;
    for (name, value) in params.iter() {
        let parsed = match name {
            "library_id" => Some(Resource::Library(value.parse().map_err(|_| invalid())?)),
            "asset_id" => Some(Resource::Asset(value.parse().map_err(|_| invalid())?)),
            "album_id" => Some(Resource::Album(value.parse().map_err(|_| invalid())?)),
            "smart_album_id" => Some(Resource::SmartAlbum(value.parse().map_err(|_| invalid())?)),
            "job_id" => Some(Resource::Job(value.parse().map_err(|_| invalid())?)),
            "import_id" => Some(Resource::Import(value.parse().map_err(|_| invalid())?)),
            "export_id" => Some(Resource::Export(value.parse().map_err(|_| invalid())?)),
            "transfer_id" => Some(Resource::Transfer(value.parse().map_err(|_| invalid())?)),
            "upload_id" => Some(Resource::Upload(value.parse().map_err(|_| invalid())?)),
            "folder_id" => Some(Resource::Root(value.parse().map_err(|_| invalid())?)),
            "variant_id" => Some(Resource::Variant(value.parse().map_err(|_| invalid())?)),
            "share_link_id" => Some(Resource::ShareLink(value.parse().map_err(|_| invalid())?)),
            _ => None,
        };
        // The library wins when a path names it and something else.
        if let Some(parsed) = parsed
            && !matches!(found, Some(Resource::Library(_)))
        {
            found = Some(parsed);
        }
    }
    Ok(found)
}

/// Middleware of the protected routes: applies the route's rule.
pub async fn authorize(State(app): State<App>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    match check(&app, &mut parts).await {
        Ok(()) => next.run(Request::from_parts(parts, body)).await,
        Err(err) => err.into_response(),
    }
}

async fn check(app: &App, parts: &mut Parts) -> Result<(), ApiError> {
    let identity = parts
        .extensions
        .get::<Identity>()
        .cloned()
        .ok_or_else(ApiError::unauthenticated)?;
    let path = parts
        .extensions
        .get::<MatchedPath>()
        .map(|p| p.as_str().trim_start_matches("/api/v1").to_owned())
        .unwrap_or_default();
    let method = if parts.method == Method::HEAD {
        "GET"
    } else {
        parts.method.as_str()
    };
    let Some(rule) = rule_for(method, &path) else {
        tracing::error!(%method, %path, "route without an access rule refused");
        return Err(ApiError::forbidden("this route has no access rule"));
    };
    match rule {
        SignedIn => Ok(()),
        ServerAdmin => match identity.actor {
            Actor::Local | Actor::User { admin: true, .. } => Ok(()),
            Actor::User { .. } => Err(ApiError::forbidden("only administrators of the server may do this")),
        },
        In(permission) => {
            let params = RawPathParams::from_request_parts(parts, &())
                .await
                .map_err(|_| ApiError::forbidden("this route has no resource to check"))?;
            let resource =
                resource(&params)?.ok_or_else(|| ApiError::forbidden("this route has no resource to check"))?;
            app.authorize(identity.actor, resource, permission).await?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_is_unique() {
        for (i, (m, p, _)) in RULES.iter().enumerate() {
            assert!(
                !RULES[i + 1..].iter().any(|(m2, p2, _)| m2 == m && p2 == p),
                "{m} {p} has two rules"
            );
        }
    }
}
