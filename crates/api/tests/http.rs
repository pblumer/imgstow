//! HTTP behaviour of the API: authentication, request guards, error format and
//! the M0 slice (library -> folder -> scan -> timeline -> thumbnail) over HTTP.
//! Uses the real catalog and file system provider; metadata and thumbnails are
//! simple stand-ins (their adapters have their own tests).

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use imgstow_api::security::REQUEST_HEADER;
use imgstow_api::{AccessKey, SecurityConfig, router};
use imgstow_application::model::{ExtractedMetadata, ToolStatus};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::MediaFormat;
use imgstow_storage::FilesystemStorage;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const KEY: &str = "0123456789abcdef0123456789abcdef-test-key";
const HOST: &str = "127.0.0.1:8787";
const ORIGIN: &str = "http://127.0.0.1:8787";

struct NoMetadata;

#[async_trait]
impl MetadataReader for NoMetadata {
    async fn read(&self, _file: &Path, _format: MediaFormat) -> AppResult<ExtractedMetadata> {
        Ok(ExtractedMetadata::default())
    }
}

struct StubRenderer;

#[async_trait]
impl ThumbnailRenderer for StubRenderer {
    fn generator(&self) -> String {
        "stub 1".into()
    }
    async fn render(&self, file: &Path, _format: MediaFormat, _edge: u32, output: &Path) -> AppResult<()> {
        if file.to_string_lossy().contains("broken") {
            return Err(AppError::Unsupported("cannot decode".into()));
        }
        tokio::fs::write(output, b"\xff\xd8thumb")
            .await
            .map_err(AppError::internal)
    }
    async fn render_edit(
        &self,
        _file: &Path,
        _format: MediaFormat,
        recipe: &imgstow_domain::EditRecipe,
        max_edge: Option<u32>,
        output: &Path,
    ) -> AppResult<()> {
        // Echoes what reached the renderer.
        let body = format!("edit {} {:?}", recipe.light.exposure, max_edge);
        tokio::fs::write(output, body).await.map_err(AppError::internal)
    }
    async fn tools(&self) -> Vec<ToolStatus> {
        vec![ToolStatus {
            name: "stub".into(),
            available: true,
            version: Some("1".into()),
            detail: None,
        }]
    }
}

struct Env {
    _data: tempfile::TempDir,
    media: tempfile::TempDir,
    app: App,
    router: Router,
}

async fn env_with(policy: impl FnOnce(&Path) -> FolderPolicy) -> Env {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    std::fs::write(media.path().join("a.jpg"), b"first").unwrap();
    std::fs::write(media.path().join("b.png"), b"second").unwrap();
    std::fs::write(media.path().join("broken.jpg"), b"third").unwrap();
    let catalog = SqliteCatalog::open(&data.path().join("db")).await.unwrap();
    let s3 = imgstow_storage_s3::S3Storage::new(imgstow_storage_s3::S3Options::new(
        data.path().join("secrets"),
        data.path().join("cache/originals"),
    ));
    let storage = imgstow_application::storage_router::StorageRouter::new(Arc::new(FilesystemStorage::new()))
        .with_s3(Arc::new(s3));
    let app = App::new(
        Arc::new(catalog),
        Arc::new(storage),
        Arc::new(NoMetadata),
        Arc::new(StubRenderer),
        AppConfig {
            folder_policy: policy(media.path()),
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let security = SecurityConfig::loopback(HOST.parse().unwrap(), AccessKey::from_secret(KEY).unwrap());
    Env {
        _data: data,
        media,
        app: app.clone(),
        router: router(app, security),
    }
}

async fn env() -> Env {
    env_with(|_| FolderPolicy::AnyLocalFolder).await
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("not JSON: {:?}", String::from_utf8_lossy(&self.body)))
    }
    fn error_code(&self) -> String {
        self.json()["error"]["code"].as_str().unwrap().to_owned()
    }
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }
}

#[derive(Default)]
struct Req {
    host: Option<&'static str>,
    origin: Option<&'static str>,
    csrf: bool,
    cookie: Option<String>,
    json: Option<Value>,
    extra: Vec<(&'static str, String)>,
}

impl Req {
    /// A request as the SPA sends it (custom header, same origin).
    fn spa() -> Self {
        Self {
            origin: Some(ORIGIN),
            csrf: true,
            ..Default::default()
        }
    }
    fn cookie(mut self, cookie: &str) -> Self {
        self.cookie = Some(cookie.to_owned());
        self
    }
    fn json(mut self, value: Value) -> Self {
        self.json = Some(value);
        self
    }
}

async fn send(router: &Router, method: Method, uri: &str, req: Req) -> Reply {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, req.host.unwrap_or(HOST));
    if let Some(origin) = req.origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if req.csrf {
        builder = builder.header(REQUEST_HEADER, "1");
    }
    if let Some(cookie) = req.cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    for (name, value) in req.extra {
        builder = builder.header(name, value);
    }
    let body = match req.json {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let response = router.clone().oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes().to_vec();
    Reply { status, headers, body }
}

/// Signs in and returns the `Cookie` header value.
async fn login(router: &Router) -> String {
    let reply = send(
        router,
        Method::POST,
        "/api/v1/session",
        Req::spa().json(json!({ "access_key": KEY })),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::NO_CONTENT,
        "{:?}",
        String::from_utf8_lossy(&reply.body)
    );
    let set_cookie = reply.header("set-cookie").to_owned();
    set_cookie.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn health_is_public_and_protected_routes_need_a_session() {
    let env = env().await;
    let reply = send(&env.router, Method::GET, "/api/v1/health", Req::default()).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json()["api_version"], "1");
    assert_eq!(reply.header("cache-control"), "no-store");
    assert_eq!(reply.header("x-content-type-options"), "nosniff");
    assert!(
        reply
            .header("content-security-policy")
            .contains("frame-ancestors 'none'")
    );

    let reply = send(&env.router, Method::GET, "/api/v1/libraries", Req::default()).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.error_code(), "unauthenticated");

    let reply = send(
        &env.router,
        Method::GET,
        "/api/v1/libraries",
        Req::default().cookie("imgstow_session=forged"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn foreign_host_headers_are_refused() {
    let env = env().await;
    for host in ["evil.example:8787", "127.0.0.1:9999", "127.0.0.1"] {
        let reply = send(
            &env.router,
            Method::GET,
            "/api/v1/health",
            Req {
                host: Some(host),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(reply.status, StatusCode::MISDIRECTED_REQUEST, "{host}");
    }
    let reply = send(
        &env.router,
        Method::GET,
        "/api/v1/health",
        Req {
            host: Some("LOCALHOST:8787"),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn login_sets_a_strict_http_only_cookie_and_logout_revokes_it() {
    let env = env().await;
    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/session",
        Req::spa().json(json!({ "access_key": KEY })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let set_cookie = reply.header("set-cookie");
    assert!(set_cookie.starts_with("imgstow_session="), "{set_cookie}");
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    assert!(!set_cookie.contains(KEY), "the cookie must not contain the access key");
    let cookie = set_cookie.split(';').next().unwrap().to_owned();

    let reply = send(
        &env.router,
        Method::GET,
        "/api/v1/session",
        Req::default().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.json()["authenticated"], true);
    let reply = send(
        &env.router,
        Method::GET,
        "/api/v1/libraries",
        Req::default().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);

    let reply = send(
        &env.router,
        Method::DELETE,
        "/api/v1/session",
        Req::spa().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert!(reply.header("set-cookie").contains("Max-Age=0"));
    let reply = send(
        &env.router,
        Method::GET,
        "/api/v1/libraries",
        Req::default().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn state_changing_requests_need_the_custom_header_and_an_allowed_origin() {
    let env = env().await;
    let cookie = login(&env.router).await;

    // Without the custom header (what a cross-site form or simple request sends).
    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/libraries",
        Req {
            origin: Some(ORIGIN),
            cookie: Some(cookie.clone()),
            json: Some(json!({ "name": "x" })),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    // With a foreign origin.
    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/libraries",
        Req {
            origin: Some("http://evil.example"),
            csrf: true,
            cookie: Some(cookie.clone()),
            json: Some(json!({ "name": "x" })),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    // Same for sign-in: a foreign page cannot obtain a session for the user.
    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/session",
        Req {
            origin: Some("http://evil.example"),
            csrf: true,
            json: Some(json!({ "access_key": KEY })),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": "Family" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.json()["name"], "Family");
}

#[tokio::test]
async fn repeated_wrong_keys_are_rate_limited() {
    let env = env().await;
    for _ in 0..10 {
        let reply = send(
            &env.router,
            Method::POST,
            "/api/v1/session",
            Req::spa().json(json!({ "access_key": "wrong" })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/session",
        Req::spa().json(json!({ "access_key": KEY })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn errors_use_one_json_format() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let get = |uri: &'static str| send(&env.router, Method::GET, uri, Req::default().cookie(&cookie));

    let reply = get("/api/v1/libraries/not-a-uuid/assets").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error_code(), "invalid_input");

    let reply = get("/api/v1/libraries/0190b7e4-0000-7000-8000-000000000000/assets").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error_code(), "not_found");

    let reply = get("/api/v1/nope").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error_code(), "not_found");
    let reply = get("/api/v2/libraries").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error_code(), "not_found");

    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "title": "missing name" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error_code(), "invalid_input");

    let big = "x".repeat(imgstow_api::MAX_BODY_BYTES + 1);
    let reply = send(
        &env.router,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": big })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn web_ui_paths_never_fall_through_to_the_api_or_the_file_system() {
    let env = env().await;
    // Client-side routes get the SPA (or the "not built" notice), never a file.
    let reply = send(&env.router, Method::GET, "/library/123", Req::default()).await;
    assert!(
        reply.status == StatusCode::OK || reply.status == StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        reply.status
    );
    assert!(reply.header("content-type").starts_with("text/html"));
    assert!(reply.header("content-security-policy").contains("default-src 'self'"));
    // apps/web/package.json exists next to dist/: a traversal would serve it.
    for path in [
        "/../package.json",
        "/assets/../../package.json",
        "/%2e%2e/package.json",
        "/..%2fpackage.json",
        "/..\\package.json",
        "/missing.js",
    ] {
        let reply = send(&env.router, Method::GET, path, Req::default()).await;
        let body = String::from_utf8_lossy(&reply.body);
        assert!(
            !body.contains("\"devDependencies\""),
            "{path} leaked a file outside dist"
        );
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn media_slice_over_http() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;

    let library = send(
        r,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": "Home" })),
    )
    .await
    .json();
    let library_id = library["id"].as_str().unwrap().to_owned();

    let media = env.media.path().to_str().unwrap().to_owned();
    let reply = send(
        r,
        Method::POST,
        &format!("/api/v1/libraries/{library_id}/folders"),
        Req::spa().cookie(&cookie).json(json!({ "path": media })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let folder = reply.json();
    assert_eq!(folder["access_mode"], "read_only");
    let folder_id = folder["id"].as_str().unwrap().to_owned();

    // Same folder again: conflict.
    let reply = send(
        r,
        Method::POST,
        &format!("/api/v1/libraries/{library_id}/folders"),
        Req::spa().cookie(&cookie).json(json!({ "path": media })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    let reply = send(
        r,
        Method::POST,
        &format!("/api/v1/folders/{folder_id}/scans"),
        Req::spa().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    let job_id = reply.json()["id"].as_str().unwrap().to_owned();

    let deadline = Instant::now() + Duration::from_secs(20);
    let job = loop {
        let job = send(
            r,
            Method::GET,
            &format!("/api/v1/jobs/{job_id}"),
            Req::default().cookie(&cookie),
        )
        .await
        .json();
        if job["status"] != "running" && job["status"] != "queued" {
            break job;
        }
        assert!(Instant::now() < deadline, "scan did not finish: {job}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(job["status"], "succeeded", "{job}");
    assert_eq!(job["added"], 3);

    let page = send(
        r,
        Method::GET,
        &format!("/api/v1/libraries/{library_id}/assets?limit=2"),
        Req::default().cookie(&cookie),
    )
    .await
    .json();
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    let cursor = page["next_cursor"].as_str().unwrap().to_owned();
    let rest = send(
        r,
        Method::GET,
        &format!(
            "/api/v1/libraries/{library_id}/assets?limit=2&cursor={}",
            encode(&cursor)
        ),
        Req::default().cookie(&cookie),
    )
    .await
    .json();
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);
    assert!(rest["next_cursor"].is_null());
    assert!(rest["total"].is_null(), "counted on the first page only");

    // Timeline summary, order, kind filter and random access by day.
    let get = |uri: String| {
        let cookie = cookie.clone();
        async move { send(r, Method::GET, &uri, Req::default().cookie(&cookie)).await }
    };
    let timeline = get(format!("/api/v1/libraries/{library_id}/timeline")).await.json();
    assert_eq!(timeline["total"], 3);
    let days = timeline["days"].as_array().unwrap();
    assert_eq!(days.iter().map(|d| d["count"].as_u64().unwrap()).sum::<u64>(), 3);
    let first_day = days[0]["day"].as_str().unwrap().to_owned();
    let newest: Vec<Value> = page["items"].as_array().unwrap().clone();
    let jumped = get(format!(
        "/api/v1/libraries/{library_id}/assets?day={first_day}&offset=1&limit=1"
    ))
    .await
    .json();
    assert_eq!(
        jumped["items"][0]["id"], newest[1]["id"],
        "day + offset reaches position 1"
    );
    let oldest = get(format!("/api/v1/libraries/{library_id}/assets?order=oldest&limit=3"))
        .await
        .json();
    assert_eq!(oldest["items"][2]["id"], newest[0]["id"]);
    let videos = get(format!("/api/v1/libraries/{library_id}/timeline?kind=videos"))
        .await
        .json();
    assert_eq!(
        (videos["total"].as_u64(), videos["days"].as_array().unwrap().len()),
        (Some(0), 0)
    );
    for bad in [
        format!("/api/v1/libraries/{library_id}/assets?day=2024-13"),
        format!(
            "/api/v1/libraries/{library_id}/assets?day={first_day}&cursor={}",
            encode(&cursor)
        ),
        format!("/api/v1/libraries/{library_id}/assets?order=random"),
        format!("/api/v1/libraries/{library_id}/timeline?kind=raw"),
        format!(
            "/api/v1/libraries/{library_id}/assets?order=oldest&cursor={}",
            encode(&cursor)
        ),
    ] {
        let reply = get(bad.clone()).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{bad}");
    }

    // Batch changes with revisions; conflicts are reported, not overwritten.
    let change_uri = format!("/api/v1/libraries/{library_id}/assets/changes");
    let post = |body: Value| {
        let cookie = cookie.clone();
        let uri = change_uri.clone();
        async move { send(r, Method::POST, &uri, Req::spa().cookie(&cookie).json(body)).await }
    };
    let version = |item: &Value| json!({ "id": item["id"], "revision": item["revision"] });
    let reply = post(json!({
        "items": [version(&newest[0]), version(&newest[1])],
        "rating": 5,
        "flag": "pick",
        "add_tags": [" Reisen / Rom "],
    }))
    .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{:?}",
        String::from_utf8_lossy(&reply.body)
    );
    let result = reply.json();
    assert_eq!(result["updated"].as_array().unwrap().len(), 2);
    let stale = post(json!({ "items": [version(&newest[0])], "favorite": true }))
        .await
        .json();
    assert_eq!(stale["conflicts"][0]["id"], newest[0]["id"]);
    assert_eq!(stale["conflicts"][0]["revision"], result["updated"][0]["revision"]);
    let detail = get(format!("/api/v1/assets/{}", newest[0]["id"].as_str().unwrap()))
        .await
        .json();
    assert_eq!(
        (detail["rating"].as_u64(), detail["flag"].as_str()),
        (Some(5), Some("pick"))
    );
    assert_eq!(detail["favorite"], false, "the stale change was not applied");
    assert_eq!(detail["tags"], json!(["Reisen/Rom"]));
    let tags = get(format!("/api/v1/libraries/{library_id}/tags")).await.json();
    assert_eq!(tags, json!([{ "path": "Reisen/Rom", "count": 2 }]));
    let rated = get(format!(
        "/api/v1/libraries/{library_id}/timeline?min_rating=5&tag=reisen"
    ))
    .await
    .json();
    assert_eq!(rated["total"], 2);
    for bad in [
        json!({ "items": [], "rating": 1 }),
        json!({ "items": [version(&newest[1])] }),
        json!({ "items": [version(&newest[1])], "rating": 6 }),
        json!({ "items": [version(&newest[1])], "add_tags": ["a//b"] }),
        json!({ "items": [version(&newest[1])], "add_tags": ["x"], "remove_tags": ["X"] }),
        json!({ "items": [version(&newest[1]), version(&newest[1])], "rating": 1 }),
        json!({ "items": [version(&newest[1])], "rating": 1, "path": "/etc" }),
    ] {
        let reply = post(bad.clone()).await;
        assert!(
            reply.status == StatusCode::BAD_REQUEST || reply.status == StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            reply.status
        );
    }
    let reply = get(format!("/api/v1/libraries/{library_id}/assets?min_rating=0")).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);

    // Albums: folder, album, media, filter, rename with revision, delete.
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let albums_uri = format!("/api/v1/libraries/{library_id}/albums");
    let folder = call(
        Method::POST,
        albums_uri.clone(),
        Some(json!({ "name": "Reisen", "kind": "folder" })),
    )
    .await;
    assert_eq!(folder.status, StatusCode::CREATED);
    let folder = folder.json();
    let album = call(
        Method::POST,
        albums_uri.clone(),
        Some(json!({ "name": " Rom ", "kind": "album", "parent_id": folder["id"] })),
    )
    .await;
    assert_eq!(album.status, StatusCode::CREATED);
    let album = album.json();
    assert_eq!(
        (album["name"].as_str(), album["revision"].as_u64()),
        (Some("Rom"), Some(1))
    );
    let dup = call(
        Method::POST,
        albums_uri.clone(),
        Some(json!({ "name": "rom", "kind": "album", "parent_id": folder["id"] })),
    )
    .await;
    assert_eq!(dup.status, StatusCode::CONFLICT);
    let album_id = album["id"].as_str().unwrap().to_owned();
    let items = call(
        Method::POST,
        format!("/api/v1/albums/{album_id}/items"),
        Some(json!({ "add": [newest[0]["id"], newest[1]["id"]] })),
    )
    .await;
    assert_eq!(items.status, StatusCode::OK);
    assert_eq!(items.json()["added"], 2);
    let into_folder = call(
        Method::POST,
        format!("/api/v1/albums/{}/items", folder["id"].as_str().unwrap()),
        Some(json!({ "add": [newest[0]["id"]] })),
    )
    .await;
    assert_eq!(into_folder.status, StatusCode::BAD_REQUEST);
    let in_album = get(format!("/api/v1/libraries/{library_id}/timeline?album={album_id}"))
        .await
        .json();
    assert_eq!(in_album["total"], 2);
    let detail = get(format!("/api/v1/assets/{}", newest[0]["id"].as_str().unwrap()))
        .await
        .json();
    assert_eq!(detail["albums"], json!([album_id]));
    let listed = get(albums_uri.clone()).await.json();
    assert_eq!(listed.as_array().unwrap().len(), 2);
    let renamed = call(
        Method::PATCH,
        format!("/api/v1/albums/{album_id}"),
        Some(json!({ "revision": 1, "name": "Roma", "parent_id": null })),
    )
    .await;
    assert_eq!(renamed.status, StatusCode::OK);
    let renamed = renamed.json();
    assert_eq!(
        (
            renamed["name"].as_str(),
            renamed["parent_id"].is_null(),
            renamed["revision"].as_u64()
        ),
        (Some("Roma"), true, Some(2))
    );
    let stale = call(
        Method::PATCH,
        format!("/api/v1/albums/{album_id}"),
        Some(json!({ "revision": 1, "name": "X" })),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    // Manual order (ADR 0023): one group without a date, moves with the
    // revision, and a cover that must be in the album.
    let (first, second) = (newest[0]["id"].clone(), newest[1]["id"].clone());
    let manual = get(format!(
        "/api/v1/libraries/{library_id}/timeline?album={album_id}&order=manual"
    ))
    .await
    .json();
    assert_eq!(manual["days"], json!([{ "day": "", "count": 2 }]));
    let page = get(format!(
        "/api/v1/libraries/{library_id}/assets?album={album_id}&order=manual&day=&offset=1"
    ))
    .await
    .json();
    assert_eq!(page["items"][0]["id"], second);
    let no_album = get(format!("/api/v1/libraries/{library_id}/assets?order=manual")).await;
    assert_eq!(no_album.status, StatusCode::BAD_REQUEST);
    let moved = call(
        Method::POST,
        format!("/api/v1/albums/{album_id}/order"),
        Some(json!({ "revision": 2, "items": [second], "before": first })),
    )
    .await;
    assert_eq!(moved.status, StatusCode::OK);
    assert_eq!(moved.json()["revision"], 3);
    let page = get(format!(
        "/api/v1/libraries/{library_id}/assets?album={album_id}&order=manual"
    ))
    .await
    .json();
    assert_eq!(page["items"][0]["id"], second);
    let stale_move = call(
        Method::POST,
        format!("/api/v1/albums/{album_id}/order"),
        Some(json!({ "revision": 2, "items": [first] })),
    )
    .await;
    assert_eq!(stale_move.status, StatusCode::CONFLICT);
    let not_member = call(
        Method::PATCH,
        format!("/api/v1/albums/{album_id}"),
        Some(json!({ "revision": 3, "cover_id": "00000000-0000-7000-8000-000000000000" })),
    )
    .await;
    assert_eq!(not_member.status, StatusCode::BAD_REQUEST);
    let cover = call(
        Method::PATCH,
        format!("/api/v1/albums/{album_id}"),
        Some(json!({ "revision": 3, "cover_id": first })),
    )
    .await;
    assert_eq!(cover.status, StatusCode::OK);
    let cover = cover.json();
    assert_eq!((&cover["cover_id"], &cover["cover_chosen"]), (&first, &json!(true)));
    let stale = call(Method::DELETE, format!("/api/v1/albums/{album_id}?revision=1"), None).await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    let deleted = call(Method::DELETE, format!("/api/v1/albums/{album_id}?revision=4"), None).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let gone = get(format!("/api/v1/libraries/{library_id}/timeline?album={album_id}")).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let still = get(format!("/api/v1/assets/{}", newest[0]["id"].as_str().unwrap())).await;
    assert_eq!(still.status, StatusCode::OK, "media stay when their album is deleted");
    for bad in [
        json!({ "name": "", "kind": "album" }),
        json!({ "name": "x", "kind": "smart" }),
        json!({ "name": "x", "kind": "album", "x": 1 }),
    ] {
        let reply = call(Method::POST, albums_uri.clone(), Some(bad.clone())).await;
        assert!(
            reply.status == StatusCode::BAD_REQUEST || reply.status == StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            reply.status
        );
    }

    // Smart albums: a rule, its view, live preview, revisions, facets.
    let smart_uri = format!("/api/v1/libraries/{library_id}/smart-albums");
    let rule = json!({ "min_rating": 5, "tags": ["reisen"] });
    let preview = call(Method::POST, format!("{smart_uri}/preview"), Some(rule.clone())).await;
    assert_eq!(preview.status, StatusCode::OK);
    assert_eq!(preview.json()["count"], 2);
    let smart = call(
        Method::POST,
        smart_uri.clone(),
        Some(json!({ "name": "Beste Reisen", "rule": rule })),
    )
    .await;
    assert_eq!(
        smart.status,
        StatusCode::CREATED,
        "{:?}",
        String::from_utf8_lossy(&smart.body)
    );
    let smart = smart.json();
    let smart_id = smart["id"].as_str().unwrap().to_owned();
    assert_eq!(smart["rule"]["tags"], json!(["reisen"]));
    let view = get(format!(
        "/api/v1/libraries/{library_id}/timeline?smart_album={smart_id}"
    ))
    .await
    .json();
    assert_eq!(view["total"], 2);
    let narrowed = get(format!(
        "/api/v1/libraries/{library_id}/assets?smart_album={smart_id}&kind=videos"
    ))
    .await
    .json();
    assert_eq!(narrowed["total"], 0, "header filters narrow a smart album further");
    let dup = call(
        Method::POST,
        smart_uri.clone(),
        Some(json!({ "name": "beste reisen", "rule": { "favorite": true } })),
    )
    .await;
    assert_eq!(dup.status, StatusCode::CONFLICT);
    let changed = call(
        Method::PATCH,
        format!("/api/v1/smart-albums/{smart_id}"),
        Some(json!({ "revision": 1, "rule": { "kind": "videos" } })),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(changed.json()["revision"], 2);
    let stale = call(
        Method::PATCH,
        format!("/api/v1/smart-albums/{smart_id}"),
        Some(json!({ "revision": 1, "name": "X" })),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    let listed = get(smart_uri.clone()).await.json();
    assert_eq!(listed[0]["rule"]["kind"], "videos");
    let facets = get(format!("/api/v1/libraries/{library_id}/facets")).await;
    assert_eq!(facets.status, StatusCode::OK);
    assert!(facets.json()["formats"].as_array().is_some_and(|f| !f.is_empty()));
    for bad in [
        json!({ "name": "x", "rule": {} }),
        json!({ "name": "x", "rule": { "sql": "1=1" } }),
        json!({ "name": "x", "rule": { "captured_from": "2024-02-30" } }),
        json!({ "name": "x", "rule": { "min_rating": 9 } }),
        json!({ "name": "x", "rule": { "formats": ["exe"] } }),
    ] {
        let reply = call(Method::POST, smart_uri.clone(), Some(bad.clone())).await;
        assert!(
            reply.status == StatusCode::BAD_REQUEST || reply.status == StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            reply.status
        );
    }
    let foreign_root = json!({ "storage_roots": ["01940000-0000-7000-8000-000000000000"] });
    let reply = call(Method::POST, format!("{smart_uri}/preview"), Some(foreign_root)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let deleted = call(
        Method::DELETE,
        format!("/api/v1/smart-albums/{smart_id}?revision=2"),
        None,
    )
    .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let gone = get(format!(
        "/api/v1/libraries/{library_id}/timeline?smart_album={smart_id}"
    ))
    .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);

    let mut items: Vec<Value> = page["items"].as_array().unwrap().clone();
    items.extend(rest["items"].as_array().unwrap().iter().cloned());
    let id_of = |name: &str| {
        items
            .iter()
            .find(|i| i["file_name"] == name)
            .unwrap_or_else(|| panic!("{name} missing"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let detail = send(
        r,
        Method::GET,
        &format!("/api/v1/assets/{}", id_of("a.jpg")),
        Req::default().cookie(&cookie),
    )
    .await
    .json();
    assert_eq!(detail["locations"][0]["relative_path"], "a.jpg");
    assert_eq!(detail["locations"][0]["presence"], "present");

    let uri = format!("/api/v1/assets/{}/thumbnail", id_of("a.jpg"));
    let reply = send(r, Method::GET, &uri, Req::default().cookie(&cookie)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), "image/jpeg");
    assert_eq!(reply.body, b"\xff\xd8thumb");
    let etag = reply.header("etag").to_owned();
    assert!(etag.starts_with('"') && etag.len() > 10, "{etag}");
    let reply = send(
        r,
        Method::GET,
        &uri,
        Req {
            cookie: Some(cookie.clone()),
            extra: vec![("if-none-match", etag)],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_MODIFIED);

    let reply = send(
        r,
        Method::GET,
        &format!("/api/v1/assets/{}/thumbnail", id_of("broken.jpg")),
        Req::default().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.error_code(), "unsupported");

    // Edit preview (EDIT-01): the recipe and the size reach the renderer;
    // invalid recipes and sizes are refused before it runs.
    let edit_uri = format!("/api/v1/assets/{}/edit-preview", id_of("a.jpg"));
    let reply = send(
        r,
        Method::POST,
        &edit_uri,
        Req::spa()
            .cookie(&cookie)
            .json(json!({ "recipe": { "version": 1, "light": { "exposure": 1.5 } }, "max_edge": 512 })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), "image/jpeg");
    assert_eq!(reply.header("cache-control"), "no-store");
    assert_eq!(reply.body, b"edit 1.5 Some(512)");
    for body in [
        json!({ "recipe": { "version": 1, "light": { "exposure": 9 } } }),
        json!({ "recipe": { "version": 2 } }),
        json!({ "recipe": { "version": 1 }, "max_edge": 4000 }),
        json!({ "recipe": { "version": 1, "light": { "glow": 1 } } }),
    ] {
        let reply = send(
            r,
            Method::POST,
            &edit_uri,
            Req::spa().cookie(&cookie).json(body.clone()),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert!(
        std::fs::read_dir(env._data.path().join("cache/edit-previews"))
            .map(|d| d.count())
            .unwrap_or(0)
            == 0,
        "edit previews are not kept"
    );

    // Metrics count what happened so far (PERF-05).
    let metrics = send(r, Method::GET, "/api/v1/system/metrics", Req::default().cookie(&cookie))
        .await
        .json();
    assert_eq!(metrics["limits"]["scan_workers"], 4);
    let thumbs = &metrics["thumbnails"];
    assert!(thumbs["hits"].as_u64().unwrap() >= 1, "{metrics}");
    assert!(thumbs["misses"].as_u64().unwrap() >= 1, "{metrics}");
    assert!(thumbs["render"]["count"].as_u64().unwrap() >= 1, "{metrics}");
    assert!(metrics["scan_files"]["count"].as_u64().unwrap() >= 2, "{metrics}");
    assert!(metrics["scan_files"]["median_ms"].is_number(), "{metrics}");
    assert!(metrics["db_round_trips"].as_u64().unwrap() > 0, "{metrics}");
    let reply = send(r, Method::GET, "/api/v1/system/metrics", Req::default()).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    // The thumbnail needs a session too.
    let reply = send(r, Method::GET, &uri, Req::default()).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    // Originals untouched.
    assert_eq!(std::fs::read(env.media.path().join("a.jpg")).unwrap(), b"first");

    let jobs = send(
        r,
        Method::GET,
        &format!("/api/v1/libraries/{library_id}/jobs"),
        Req::default().cookie(&cookie),
    )
    .await
    .json();
    assert_eq!(jobs.as_array().unwrap().len(), 1);

    let reply = send(
        r,
        Method::POST,
        &format!("/api/v1/jobs/{job_id}/cancel"),
        Req::spa().cookie(&cookie),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn server_folder_policy_is_enforced_over_http() {
    let env = env_with(|media| FolderPolicy::AllowList(vec![dunce::canonicalize(media).unwrap()])).await;
    let cookie = login(&env.router).await;
    let system = send(
        &env.router,
        Method::GET,
        "/api/v1/system",
        Req::default().cookie(&cookie),
    )
    .await
    .json();
    assert_eq!(system["folder_policy"], "allow_list");
    assert_eq!(system["media_roots"].as_array().unwrap().len(), 1);

    let library = send(
        &env.router,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": "Server" })),
    )
    .await
    .json();
    let outside = tempfile::tempdir().unwrap();
    let reply = send(
        &env.router,
        Method::POST,
        &format!("/api/v1/libraries/{}/folders", library["id"].as_str().unwrap()),
        Req::spa()
            .cookie(&cookie)
            .json(json!({ "path": outside.path().to_str().unwrap() })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.error_code(), "forbidden");
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn folder_tree_and_folder_timeline() {
    let env = env().await;
    std::fs::create_dir_all(env.media.path().join("Noel/2024")).unwrap();
    std::fs::write(env.media.path().join("Noel/2024/c.jpg"), b"fourth").unwrap();
    let cookie = login(&env.router).await;
    let r = &env.router;
    let get = |uri: String| {
        let cookie = cookie.clone();
        async move { send(r, Method::GET, &uri, Req::default().cookie(&cookie)).await }
    };

    let library = send(
        r,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": "L" })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let folder = send(
        r,
        Method::POST,
        &format!("/api/v1/libraries/{library}/folders"),
        Req::spa()
            .cookie(&cookie)
            .json(json!({ "path": env.media.path().to_str().unwrap() })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let job = send(
        r,
        Method::POST,
        &format!("/api/v1/folders/{folder}/scans"),
        Req::spa().cookie(&cookie),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    while get(format!("/api/v1/jobs/{job}")).await.json()["status"] == "running" {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let tree = get(format!("/api/v1/folders/{folder}/tree")).await.json();
    let view: Vec<(String, u64, u64)> = tree
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n["path"].as_str().unwrap().to_owned(),
                n["media_count"].as_u64().unwrap(),
                n["total_count"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        view,
        vec![("".into(), 3, 4), ("Noel".into(), 0, 1), ("Noel/2024".into(), 1, 1)]
    );

    let base = format!("/api/v1/libraries/{library}/assets?folder={folder}");
    assert_eq!(get(base.clone()).await.json()["total"], 3, "top level only");
    assert_eq!(get(format!("{base}&recursive=true")).await.json()["total"], 4);
    assert_eq!(get(format!("{base}&path=Noel")).await.json()["total"], 0);
    let deep = get(format!("{base}&path=Noel%2F2024")).await.json();
    assert_eq!(deep["items"][0]["file_name"], "c.jpg");

    let reply = get(format!("{base}&path=..%2Fetc")).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let reply = get(format!("/api/v1/libraries/{library}/assets?path=Noel")).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "path needs folder");

    // A folder of another library is not accepted.
    let other = send(
        r,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": "O" })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let reply = get(format!("/api/v1/libraries/{other}/assets?folder={folder}")).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

/// Reads server-sent events from a streaming body until `want` events named
/// `name` arrived; returns their data lines.
async fn read_events(body: &mut Body, name: &str, want: usize) -> Vec<Value> {
    let mut buffer = String::new();
    let mut found = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while found.len() < want {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let frame = tokio::time::timeout(remaining, body.frame())
            .await
            .expect("events arrive in time")
            .expect("stream stays open")
            .unwrap();
        let Ok(data) = frame.into_data() else { continue };
        buffer.push_str(&String::from_utf8_lossy(&data));
        while let Some(end) = buffer.find("\n\n") {
            let block: String = buffer.drain(..end + 2).collect();
            let mut event = None;
            let mut payload = None;
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event: ") {
                    event = Some(v.to_owned());
                }
                if let Some(v) = line.strip_prefix("data: ") {
                    payload = Some(v.to_owned());
                }
            }
            if event.as_deref() == Some(name) {
                found.push(serde_json::from_str(&payload.unwrap()).unwrap());
            }
        }
    }
    found
}

#[tokio::test]
async fn job_progress_is_streamed_as_server_sent_events() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let library = send(
        r,
        Method::POST,
        "/api/v1/libraries",
        Req::spa().cookie(&cookie).json(json!({ "name": "L" })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let folder = send(
        r,
        Method::POST,
        &format!("/api/v1/libraries/{library}/folders"),
        Req::spa()
            .cookie(&cookie)
            .json(json!({ "path": env.media.path().to_str().unwrap() })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let events_request = |library: &str| {
        Request::builder()
            .uri(format!("/api/v1/libraries/{library}/events"))
            .header(header::HOST, HOST)
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap()
    };
    // Without a session: refused like every other API route.
    let anonymous = Request::builder()
        .uri(format!("/api/v1/libraries/{library}/events"))
        .header(header::HOST, HOST)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        r.clone().oneshot(anonymous).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    // Unknown library: 404, not an empty stream.
    let unknown = r
        .clone()
        .oneshot(events_request("01900000-0000-7000-8000-000000000000"))
        .await
        .unwrap();
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);

    let response = r.clone().oneshot(events_request(&library)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let mut body = response.into_body();

    let job = send(
        r,
        Method::POST,
        &format!("/api/v1/folders/{folder}/scans"),
        Req::spa().cookie(&cookie),
    )
    .await
    .json();
    // Events until the job is finished: the first one is the running job.
    let mut events = Vec::new();
    while !events
        .last()
        .is_some_and(|e: &Value| e["status"] != "running" && e["status"] != "queued")
    {
        events.extend(read_events(&mut body, "job", 1).await);
    }
    assert!(
        events
            .iter()
            .all(|e| e["id"] == job["id"] && e["library_id"] == library.as_str())
    );
    assert_eq!(events[0]["status"], "running");
    let last = events.last().unwrap();
    assert_eq!(
        (last["status"].as_str(), last["added"].as_u64()),
        (Some("succeeded"), Some(3)),
        "{last}"
    );

    // Signing out ends a stream at its next event: no progress after logout.
    let response = r.clone().oneshot(events_request(&library)).await.unwrap();
    let mut second = response.into_body();
    let reply = send(r, Method::DELETE, "/api/v1/session", Req::spa().cookie(&cookie)).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let cookie2 = login(&env.router).await;
    send(
        r,
        Method::POST,
        &format!("/api/v1/folders/{folder}/scans"),
        Req::spa().cookie(&cookie2),
    )
    .await;
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        let mut data = Vec::new();
        while let Some(frame) = second.frame().await {
            if let Ok(chunk) = frame.unwrap().into_data() {
                data.extend_from_slice(&chunk);
            }
        }
        data
    })
    .await
    .expect("the stream of a signed-out session ends");
    assert!(
        !String::from_utf8_lossy(&ended).contains("event: job"),
        "no job event after sign-out"
    );

    // Shutdown ends the stream (of a valid session, without further events), so
    // a graceful shutdown does not wait forever.
    drop(body);
    let request = Request::builder()
        .uri(format!("/api/v1/libraries/{library}/events"))
        .header(header::HOST, HOST)
        .header(header::COOKIE, &cookie2)
        .body(Body::empty())
        .unwrap();
    let mut third = r.clone().oneshot(request).await.unwrap().into_body();
    env.app.close_events();
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(frame) = third.frame().await {
            frame.unwrap();
        }
    })
    .await;
    assert!(end.is_ok(), "the stream ends after close_events");
}

/// Edit variants with undo, redo, a dropped redo branch, conflicts and the
/// smart album criterion "edited" (EDIT-01, CAT-06, LIB-03.2).
#[tokio::test]
async fn edit_variants_over_http() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let library = call(Method::POST, "/api/v1/libraries".into(), Some(json!({ "name": "L" })))
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let folder = call(
        Method::POST,
        format!("/api/v1/libraries/{library}/folders"),
        Some(json!({ "path": env.media.path().to_str().unwrap() })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let job = call(Method::POST, format!("/api/v1/folders/{folder}/scans"), None)
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let job = call(Method::GET, format!("/api/v1/jobs/{job}"), None).await.json();
        if job["status"] != "running" && job["status"] != "queued" {
            break;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let page = call(
        Method::GET,
        format!("/api/v1/libraries/{library}/assets?limit=10"),
        None,
    )
    .await
    .json();
    let asset = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["file_name"] == "a.jpg")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let edits = format!("/api/v1/assets/{asset}/edits");
    let count_edited = |edited: bool| {
        let library = library.clone();
        let call = &call;
        async move {
            call(
                Method::POST,
                format!("/api/v1/libraries/{library}/smart-albums/preview"),
                Some(json!({ "edited": edited })),
            )
            .await
            .json()["count"]
                .as_u64()
                .unwrap()
        }
    };

    assert_eq!(call(Method::GET, edits.clone(), None).await.json(), json!([]));
    let reply = call(Method::POST, edits.clone(), Some(json!({ "name": "Edit" }))).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let v = reply.json();
    assert_eq!((v["head"].as_u64(), v["edited"].as_bool()), (Some(0), Some(false)));
    let id = v["id"].as_str().unwrap().to_owned();
    let reply = call(Method::POST, edits.clone(), Some(json!({ "name": " edit " }))).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "names are unique per medium, case-insensitive"
    );

    let save = |revision: &Value, exposure: f64| {
        let id = id.clone();
        let body = json!({ "revision": revision, "recipe": { "version": 1, "light": { "exposure": exposure } } });
        let call = &call;
        async move { call(Method::PUT, format!("/api/v1/edits/{id}/recipe"), Some(body)).await }
    };
    let step = |revision: &Value, step: &str| {
        let id = id.clone();
        let body = json!({ "revision": revision, "step": step });
        let call = &call;
        async move { call(Method::POST, format!("/api/v1/edits/{id}/steps"), Some(body)).await }
    };

    let v = save(&v["revision"], 1.0).await.json();
    let v = save(&v["revision"], 2.0).await.json();
    assert_eq!((v["head"].as_u64(), v["latest"].as_u64()), (Some(2), Some(2)));
    assert_eq!(v["recipe"]["light"]["exposure"], 2.0);
    assert_eq!(count_edited(true).await, 1);
    assert_eq!(count_edited(false).await, 2);

    // A stale token is a visible conflict, not a silent overwrite.
    let stale = json!(1);
    assert_eq!(save(&stale, 3.0).await.status, StatusCode::CONFLICT);

    let v = step(&v["revision"], "undo").await.json();
    assert_eq!(
        (v["head"].as_u64(), v["recipe"]["light"]["exposure"].as_f64()),
        (Some(1), Some(1.0))
    );
    let v = step(&v["revision"], "undo").await.json();
    assert_eq!((v["head"].as_u64(), v["edited"].as_bool()), (Some(0), Some(false)));
    assert_eq!(count_edited(true).await, 0, "undone to the original");
    assert_eq!(step(&v["revision"], "undo").await.status, StatusCode::BAD_REQUEST);
    let v = step(&v["revision"], "redo").await.json();
    assert_eq!(v["head"], 1);
    // Saving here drops revision 2 (the redo branch).
    let v = save(&v["revision"], 0.5).await.json();
    assert_eq!((v["head"].as_u64(), v["latest"].as_u64()), (Some(2), Some(2)));
    assert_eq!(v["recipe"]["light"]["exposure"], 0.5);
    assert_eq!(step(&v["revision"], "redo").await.status, StatusCode::BAD_REQUEST);
    let history = call(Method::GET, format!("/api/v1/edits/{id}/history"), None)
        .await
        .json();
    let numbers: Vec<u64> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["number"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, vec![2, 1]);

    // Invalid recipes never reach the catalog.
    let reply = call(
        Method::PUT,
        format!("/api/v1/edits/{id}/recipe"),
        Some(json!({ "revision": v["revision"], "recipe": { "version": 1, "light": { "exposure": 50 } } })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);

    // A second variant starts from a copy; renaming and deleting.
    let reply = call(
        Method::POST,
        edits.clone(),
        Some(json!({ "name": "Black and white", "recipe": { "version": 1, "color": { "black_and_white": true } } })),
    )
    .await;
    let second = reply.json();
    assert_eq!(
        (second["head"].as_u64(), second["edited"].as_bool()),
        (Some(1), Some(true))
    );
    let renamed = call(
        Method::PATCH,
        format!("/api/v1/edits/{}", second["id"].as_str().unwrap()),
        Some(json!({ "revision": second["revision"], "name": "Mono" })),
    )
    .await
    .json();
    assert_eq!(renamed["name"], "Mono");
    let reply = call(
        Method::DELETE,
        format!(
            "/api/v1/edits/{}?revision={}",
            renamed["id"].as_str().unwrap(),
            renamed["revision"]
        ),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let list = call(Method::GET, edits.clone(), None).await.json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["name"], "Edit");

    // Originals untouched.
    assert_eq!(std::fs::read(env.media.path().join("a.jpg")).unwrap(), b"first");
}

#[tokio::test]
async fn duplicates_over_http() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let library = call(Method::POST, "/api/v1/libraries".into(), Some(json!({ "name": "L" })))
        .await
        .json();
    std::fs::create_dir_all(env.media.path().join("copies")).unwrap();
    std::fs::copy(env.media.path().join("a.jpg"), env.media.path().join("copies/a.jpg")).unwrap();
    let library = library["id"].as_str().unwrap().to_owned();
    let folder = call(
        Method::POST,
        format!("/api/v1/libraries/{library}/folders"),
        Some(json!({ "path": env.media.path().to_str().unwrap() })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let scan = || async {
        let job = call(Method::POST, format!("/api/v1/folders/{folder}/scans"), None)
            .await
            .json()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let job = call(Method::GET, format!("/api/v1/jobs/{job}"), None).await.json();
            if job["status"] != "running" && job["status"] != "queued" {
                return job;
            }
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    assert_eq!(scan().await["added"], 4);
    let base = format!("/api/v1/libraries/{library}/duplicates");
    let summary = call(Method::GET, format!("{base}/summary"), None).await.json();
    assert_eq!(
        (summary["groups"].as_u64(), summary["extra"].as_u64()),
        (Some(1), Some(1))
    );
    let page = call(Method::GET, format!("{base}?limit=10"), None).await.json();
    let group = &page["groups"][0];
    assert_eq!(group["assets"].as_array().unwrap().len(), 2);
    assert!(group["assets"][0]["locations"][0]["relative_path"].is_string());
    let sha = group["sha256"].clone();
    let keep = group["suggested"].clone();
    let other = group["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].clone())
        .find(|id| *id != keep)
        .unwrap();

    let bad = call(Method::GET, format!("{base}?cursor=x"), None).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let bad = call(
        Method::POST,
        format!("{base}/resolve"),
        Some(json!({ "decisions": [{ "sha256": sha, "keep": keep, "trash": [] }] })),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let ignored = call(
        Method::POST,
        format!("{base}/ignore"),
        Some(json!({ "sha256": sha, "ignored": true })),
    )
    .await;
    assert_eq!(ignored.status, StatusCode::NO_CONTENT);
    let summary = call(Method::GET, format!("{base}/summary"), None).await.json();
    assert_eq!(
        (summary["groups"].as_u64(), summary["ignored"].as_u64()),
        (Some(0), Some(1))
    );
    call(
        Method::POST,
        format!("{base}/ignore"),
        Some(json!({ "sha256": sha, "ignored": false })),
    )
    .await;

    let done = call(
        Method::POST,
        format!("{base}/resolve"),
        Some(json!({ "decisions": [{ "sha256": sha, "keep": keep, "trash": [other] }] })),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK);
    let done = done.json();
    assert_eq!(
        (done["resolved"].as_u64(), done["trashed"].as_u64()),
        (Some(1), Some(1))
    );
    assert_eq!(done["stale"], json!([]));
    let summary = call(Method::GET, format!("{base}/summary"), None).await.json();
    assert_eq!(summary["groups"], 0);
    assert!(
        env.media.path().join("copies/a.jpg").exists(),
        "files are never touched"
    );
}

#[tokio::test]
async fn trash_restore_purge_and_rescan() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let library = call(Method::POST, "/api/v1/libraries".into(), Some(json!({ "name": "L" })))
        .await
        .json();
    assert_eq!(library["trash_retention_days"], 30);
    let library = library["id"].as_str().unwrap().to_owned();
    let folder = call(
        Method::POST,
        format!("/api/v1/libraries/{library}/folders"),
        Some(json!({ "path": env.media.path().to_str().unwrap() })),
    )
    .await
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let scan = || async {
        let job = call(Method::POST, format!("/api/v1/folders/{folder}/scans"), None)
            .await
            .json()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let job = call(Method::GET, format!("/api/v1/jobs/{job}"), None).await.json();
            if job["status"] != "running" && job["status"] != "queued" {
                return job;
            }
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    assert_eq!(scan().await["added"], 3);
    let total = |query: &'static str| {
        let library = library.clone();
        async move {
            call(
                Method::GET,
                format!("/api/v1/libraries/{library}/timeline{query}"),
                None,
            )
            .await
            .json()["total"]
                .as_u64()
                .unwrap()
        }
    };
    let items = call(Method::GET, format!("/api/v1/libraries/{library}/assets"), None)
        .await
        .json()["items"]
        .clone();
    let id_of = |name: &str| {
        items
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["file_name"] == name)
            .unwrap()["id"]
            .clone()
    };
    let a = id_of("a.jpg");
    let b = id_of("b.png");
    let trash_uri = format!("/api/v1/libraries/{library}/trash");

    let moved = call(Method::POST, trash_uri.clone(), Some(json!({ "ids": [a, b] }))).await;
    assert_eq!(moved.status, StatusCode::OK);
    assert_eq!(moved.json()["changed"], 2);
    assert_eq!(total("").await, 1);
    assert_eq!(total("?trash=true").await, 2);
    let detail = call(Method::GET, format!("/api/v1/assets/{}", a.as_str().unwrap()), None)
        .await
        .json();
    assert!(detail["trashed_at"].is_string());
    let restored = call(
        Method::POST,
        format!("{trash_uri}/restore"),
        Some(json!({ "ids": [b] })),
    )
    .await;
    assert_eq!(restored.json()["changed"], 1);
    assert_eq!(total("").await, 2);

    // Only trashed media can be removed for good; the file stays in the folder.
    let purged = call(
        Method::POST,
        format!("{trash_uri}/purge"),
        Some(json!({ "ids": [a, b] })),
    )
    .await;
    assert_eq!(purged.json()["changed"], 1, "b is not in the trash");
    assert!(env.media.path().join("a.jpg").exists(), "files are never touched");
    let gone = call(Method::GET, format!("/api/v1/assets/{}", a.as_str().unwrap()), None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    // A rescan leaves the unchanged file out ...
    let job = scan().await;
    assert_eq!((job["added"].as_u64(), job["missing"].as_u64()), (Some(0), Some(0)));
    assert_eq!(total("").await, 2);
    // ... but a changed file is a new medium.
    std::fs::write(env.media.path().join("a.jpg"), b"first, edited").unwrap();
    assert_eq!(scan().await["added"], 1);
    assert_eq!(total("").await, 3);

    // Empty the trash; retention can be changed within limits.
    call(Method::POST, trash_uri.clone(), Some(json!({ "ids": [b] }))).await;
    assert_eq!(
        env.app.purge_expired_trash().await.unwrap(),
        0,
        "within the retention period"
    );
    let emptied = call(Method::POST, format!("{trash_uri}/empty"), None).await;
    assert_eq!(emptied.json()["changed"], 1);
    assert_eq!(total("?trash=true").await, 0);
    let changed = call(
        Method::PATCH,
        format!("/api/v1/libraries/{library}"),
        Some(json!({ "trash_retention_days": 7 })),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(changed.json()["trash_retention_days"], 7);
    for bad in [
        json!({ "trash_retention_days": 0 }),
        json!({ "trash_retention_days": 4000 }),
    ] {
        let reply = call(Method::PATCH, format!("/api/v1/libraries/{library}"), Some(bad)).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    for bad in [json!({ "ids": [] }), json!({ "ids": [a, a] }), json!({ "ids": ["x"] })] {
        let reply = call(Method::POST, trash_uri.clone(), Some(bad.clone())).await;
        assert!(
            reply.status == StatusCode::BAD_REQUEST || reply.status == StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            reply.status
        );
    }
}

#[tokio::test]
async fn metadata_export_over_http() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let library = call(Method::POST, "/api/v1/libraries".into(), Some(json!({ "name": "L" })))
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let out = env.media.path().parent().unwrap().join(format!(
        "exports-{}",
        env.media.path().file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir_all(&out).unwrap();
    let uri = format!("/api/v1/libraries/{library}/exports");
    let bad = call(
        Method::POST,
        uri.clone(),
        Some(json!({ "parent": out.to_str().unwrap(), "zip": true })),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let started = call(
        Method::POST,
        uri.clone(),
        Some(json!({ "parent": out.to_str().unwrap() })),
    )
    .await;
    assert_eq!(started.status, StatusCode::ACCEPTED);
    let id = started.json()["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    let export = loop {
        let export = call(Method::GET, format!("/api/v1/exports/{id}"), None).await.json();
        if export["status"] != "running" {
            break export;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(export["status"], "finished", "{export}");
    assert!(
        out.join(export["folder"].as_str().unwrap())
            .join("manifest.json")
            .is_file()
    );
    let list = call(Method::GET, uri, None).await.json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    std::fs::remove_dir_all(&out).unwrap();
}

#[tokio::test]
async fn managed_folder_and_import_over_http() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let library = call(Method::POST, "/api/v1/libraries".into(), Some(json!({ "name": "L" })))
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let target = env.media.path().parent().unwrap().join(format!(
        "managed-{}",
        env.media.path().file_name().unwrap().to_string_lossy()
    ));
    let managed = call(
        Method::POST,
        format!("/api/v1/libraries/{library}/managed-folders"),
        Some(json!({ "path": target.to_str().unwrap() })),
    )
    .await;
    assert_eq!(managed.status, StatusCode::CREATED);
    let managed = managed.json();
    assert_eq!(managed["access_mode"], "read_write");
    let managed_id = managed["id"].as_str().unwrap().to_owned();
    let root = call(Method::GET, format!("/api/v1/folders/{managed_id}/tree"), None).await;
    assert_eq!(root.status, StatusCode::OK);

    let plan = call(
        Method::POST,
        format!("/api/v1/libraries/{library}/imports"),
        Some(json!({ "source": env.media.path().to_str().unwrap(), "target_root_id": managed_id, "layout": "flat" })),
    )
    .await;
    assert_eq!(plan.status, StatusCode::ACCEPTED, "{:?}", plan.json());
    let import = plan.json()["id"].as_str().unwrap().to_owned();
    let wait_for = |status: &'static str| {
        let import = import.clone();
        async move {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let current = call(Method::GET, format!("/api/v1/imports/{import}"), None)
                    .await
                    .json();
                if current["status"] == status {
                    return current;
                }
                assert!(Instant::now() < deadline, "{current}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    };
    let planned = wait_for("planned").await;
    assert_eq!(planned["summary"]["to_copy"], 3);
    assert_eq!(planned["summary"]["files"], 3);
    let items = call(
        Method::GET,
        format!("/api/v1/imports/{import}/items?action=copy&limit=2"),
        None,
    )
    .await
    .json();
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[0]["state"], "planned");
    let after = items[1]["seq"].as_u64().unwrap();
    let rest = call(
        Method::GET,
        format!("/api/v1/imports/{import}/items?after={after}"),
        None,
    )
    .await
    .json();
    assert_eq!(rest.as_array().unwrap().len(), 1);

    let started = call(Method::POST, format!("/api/v1/imports/{import}/start"), None).await;
    assert_eq!(started.status, StatusCode::ACCEPTED);
    let done = wait_for("finished").await;
    assert_eq!(done["summary"]["committed"], 3);
    assert!(target.join("a.jpg").is_file());
    let again = call(Method::POST, format!("/api/v1/imports/{import}/start"), None).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let list = call(Method::GET, format!("/api/v1/libraries/{library}/imports"), None)
        .await
        .json();
    assert_eq!(list.as_array().unwrap().len(), 1);

    // Bad input: unknown layout, unknown field, referenced target.
    for bad in [
        json!({ "source": "/x", "target_root_id": managed_id, "layout": "by_camera" }),
        json!({ "source": "/x", "target_root_id": managed_id, "delete_source": true }),
    ] {
        let reply = call(Method::POST, format!("/api/v1/libraries/{library}/imports"), Some(bad)).await;
        assert!(reply.status.is_client_error(), "{}", reply.status);
    }
    let _ = std::fs::remove_dir_all(&target);
}

/// LIB-02.6 (ADR 0040): no map tiles from the internet until a provider is
/// chosen; then the page may load images from that host and no other.
#[tokio::test]
async fn map_tiles_are_allowed_only_from_the_chosen_provider() {
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let page_policy = || async {
        send(r, Method::GET, "/", Req::default())
            .await
            .header("content-security-policy")
            .to_owned()
    };
    let call = |method: Method, uri: &'static str, body: Option<Value>| {
        let req = Req::spa().cookie(&cookie);
        let req = match body {
            Some(body) => req.json(body),
            None => req,
        };
        send(r, method, uri, req)
    };

    let settings = call(Method::GET, "/api/v1/settings/map", None).await.json();
    assert_eq!(settings["tiles"]["provider"], "offline");
    assert!(settings["url_template"].is_null());
    assert!(page_policy().await.contains("img-src 'self' data: blob:;"));

    let reply = call(
        Method::PUT,
        "/api/v1/settings/map",
        Some(json!({ "provider": "swisstopo" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json()["attribution"], "© swisstopo");
    let policy = page_policy().await;
    assert!(
        policy.contains("img-src 'self' data: blob: https://wmts.geo.admin.ch;"),
        "{policy}"
    );
    assert!(!policy.contains("openstreetmap"));
    // API responses never carry it (they are not pages).
    let api = call(Method::GET, "/api/v1/settings/map", None).await;
    assert!(!api.header("content-security-policy").contains("geo.admin.ch"));

    // A custom provider must be plain https with {z}, {x} and {y}.
    let reply = call(
        Method::PUT,
        "/api/v1/settings/map",
        Some(json!({ "provider": "custom", "url_template": "http://evil.example/{z}/{x}/{y}", "attribution": "x" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(
        page_policy().await.contains("https://wmts.geo.admin.ch;"),
        "a refused change keeps the choice"
    );

    call(
        Method::PUT,
        "/api/v1/settings/map",
        Some(json!({ "provider": "offline" })),
    )
    .await;
    assert!(page_policy().await.contains("img-src 'self' data: blob:;"));

    // The map of a library: bad views and zooms are refused.
    let library = call(Method::POST, "/api/v1/libraries", Some(json!({ "name": "L" })))
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let get = |uri: String| {
        let cookie = cookie.clone();
        async move { send(r, Method::GET, &uri, Req::spa().cookie(&cookie)).await }
    };
    let ok = get(format!("/api/v1/libraries/{library}/map?view=-90,-180,90,180&zoom=0")).await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.json()["clusters"], json!([]));
    for query in ["view=1,2,3&zoom=1", "view=-90,-180,90,180&zoom=25", "zoom=1"] {
        let reply = get(format!("/api/v1/libraries/{library}/map?{query}")).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{query}");
    }
    let reply = get(format!("/api/v1/libraries/{library}/assets?area=50,0,40,1")).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

/// STO-02 (ADR 0047): a bucket prefix is added and scanned over HTTP. The
/// key is checked before it is kept, never appears in a response, and
/// endpoints the installation does not reach are refused.
#[tokio::test]
async fn s3_roots_over_http() {
    use imgstow_storage_s3::testing::{ACCESS_KEY, SECRET_KEY, TestServer};
    let s3 = TestServer::start().await;
    s3.create_bucket("family").await;
    s3.put("family", "2024/a.jpg", b"first").await;
    s3.put("family", "2024/b.png", b"second").await;
    s3.put("family", "other/c.jpg", b"third").await;
    let env = env().await;
    let cookie = login(&env.router).await;
    let r = &env.router;
    let call = |method: Method, uri: String, body: Option<Value>| {
        let cookie = cookie.clone();
        async move {
            let req = Req::spa().cookie(&cookie);
            let req = match body {
                Some(body) => req.json(body),
                None => req,
            };
            send(r, method, &uri, req).await
        }
    };
    let library = call(Method::POST, "/api/v1/libraries".into(), Some(json!({ "name": "L" })))
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let uri = format!("/api/v1/libraries/{library}/s3-roots");
    let request = |secret: &str, endpoint: &str| {
        json!({
            "endpoint": endpoint,
            "bucket": "family",
            "prefix": "2024",
            "access_key_id": ACCESS_KEY,
            "secret_access_key": secret,
        })
    };
    let refused = call(
        Method::POST,
        uri.clone(),
        Some(request("wrong-secret-value", &s3.endpoint())),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{:?}", refused.json());
    assert!(!String::from_utf8_lossy(&refused.body).contains("wrong-secret-value"));
    let metadata = call(
        Method::POST,
        uri.clone(),
        Some(request(SECRET_KEY, "http://169.254.169.254")),
    )
    .await;
    assert_eq!(metadata.status, StatusCode::FORBIDDEN);

    let added = call(Method::POST, uri.clone(), Some(request(SECRET_KEY, &s3.endpoint()))).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.json());
    let body = String::from_utf8_lossy(&added.body).into_owned();
    assert!(!body.contains(SECRET_KEY) && !body.contains(ACCESS_KEY), "{body}");
    let root = added.json();
    assert_eq!(root["provider"], "s3");
    assert_eq!(root["access_mode"], "read_only");
    assert_eq!(root["display_name"], "family/2024");
    assert_eq!(root["connection"]["prefix"], "2024/");
    let overlap = call(Method::POST, uri.clone(), Some(request(SECRET_KEY, &s3.endpoint()))).await;
    assert_eq!(overlap.status, StatusCode::CONFLICT);
    let listed = call(Method::GET, format!("/api/v1/libraries/{library}/folders"), None).await;
    assert!(!String::from_utf8_lossy(&listed.body).contains(SECRET_KEY));

    let root_id = root["id"].as_str().unwrap();
    let scan = call(Method::POST, format!("/api/v1/folders/{root_id}/scans"), None).await;
    assert_eq!(scan.status, StatusCode::ACCEPTED, "{:?}", scan.json());
    let job = scan.json()["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    let finished = loop {
        let current = call(Method::GET, format!("/api/v1/jobs/{job}"), None).await.json();
        if current["status"] != "running" && current["status"] != "queued" {
            break current;
        }
        assert!(Instant::now() < deadline, "{current}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(finished["status"], "succeeded", "{finished}");
    assert_eq!(finished["added"], 2, "only the prefix: {finished}");
}
