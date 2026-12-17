//! The shared web UI (`apps/web`), embedded into the binary at build time.
//!
//! Release builds contain the files of `apps/web/dist` as they were when the
//! crate was compiled; debug builds read them from disk. If the UI was not
//! built, a short notice is served instead.

use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../apps/web/dist/"]
#[allow_missing = true]
struct WebAssets;

const NOT_BUILT: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>imgstow</title>\
<p>The imgstow web interface has not been built. Run <code>npm ci &amp;&amp; npm run build</code> in \
<code>apps/web</code> and rebuild the server. The API is available under <code>/api/v1</code>.</p></html>";

/// Serves a file of the SPA, or `index.html` for client-side routes.
pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    // Debug builds read the files from disk: never let a path leave dist/.
    if path.split('/').any(|s| s == ".." || s == ".") || path.contains('\\') || path.contains('%') {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !path.is_empty()
        && let Some(file) = WebAssets::get(path)
    {
        // Vite puts content-hashed bundles below assets/.
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return file_response(path, file, cache);
    }
    // Paths with a file extension that do not exist are real 404s.
    let last = path.rsplit('/').next().unwrap_or("");
    if last.contains('.') {
        return StatusCode::NOT_FOUND.into_response();
    }
    match WebAssets::get("index.html") {
        Some(file) => file_response("index.html", file, "no-cache"),
        None => (StatusCode::SERVICE_UNAVAILABLE, Html(NOT_BUILT)).into_response(),
    }
}

fn file_response(path: &str, file: rust_embed::EmbeddedFile, cache: &'static str) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = file.data.into_owned().into_response();
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}
