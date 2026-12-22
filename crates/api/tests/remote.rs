//! Remote mode (DEP-02, SEC-01.1, ADR 0058): the public HTTPS address is
//! accepted as Host and Origin, cookies are `Secure` and responses carry
//! HSTS; `X-Forwarded-For` counts only from a trusted proxy; requests per
//! client address are limited (ADR 0071).

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use imgstow_api::security::REQUEST_HEADER;
use imgstow_api::{AccessKey, PublicAddress, RequestLimit, SecurityConfig, router};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::model::{ExtractedMetadata, ToolStatus};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppResult, FolderPolicy};
use imgstow_domain::MediaFormat;
use imgstow_storage::FilesystemStorage;
use serde_json::json;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use tower::ServiceExt;

const SETUP: &str = "setup-token-0123456789abcdef0123456789";
const PUBLIC: &str = "photos.example";
const PROXY: &str = "10.0.0.2";

struct NoMetadata;

#[async_trait]
impl MetadataReader for NoMetadata {
    async fn read(&self, _file: &Path, _format: MediaFormat) -> AppResult<ExtractedMetadata> {
        Ok(ExtractedMetadata::default())
    }
}

struct NoRenderer;

#[async_trait]
impl ThumbnailRenderer for NoRenderer {
    fn generator(&self) -> String {
        "none".into()
    }
    async fn render(&self, _file: &Path, _format: MediaFormat, _edge: u32, _output: &Path) -> AppResult<()> {
        Err(imgstow_application::AppError::Unsupported("no renderer".into()))
    }
    async fn tools(&self) -> Vec<ToolStatus> {
        Vec::new()
    }
}

async fn remote_router(data: &Path) -> Router {
    remote_router_limited(data, Some(RequestLimit::DEFAULT)).await
}

async fn remote_router_limited(data: &Path, limit: Option<RequestLimit>) -> Router {
    let catalog = imgstow_catalog::testing::open(&data.join("db")).await;
    let app = App::new(
        catalog,
        Arc::new(FilesystemStorage::new()),
        Arc::new(NoMetadata),
        Arc::new(NoRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.join("cache"),
            thumbnail_concurrency: 1,
            scan_concurrency: 1,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let public = PublicAddress::parse(&format!("https://{PUBLIC}/")).unwrap();
    let security = SecurityConfig::loopback("0.0.0.0:8787".parse().unwrap(), AccessKey::generate())
        .with_accounts(Some(AccessKey::from_secret(SETUP).unwrap()), SessionPolicy::default())
        .with_public_address(&public, false, vec![PROXY.parse().unwrap()])
        .with_request_limit(limit);
    router(app, security)
}

/// A sign-in attempt from `peer` with `X-Forwarded-For: forwarded`.
async fn sign_in(router: &Router, peer: &str, forwarded: Option<&str>, username: &str) -> axum::response::Response {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/session")
        .header(header::HOST, PUBLIC)
        .header(header::ORIGIN, format!("https://{PUBLIC}"))
        .header(REQUEST_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(forwarded) = forwarded {
        request = request.header("x-forwarded-for", forwarded);
    }
    let mut request = request
        .body(Body::from(
            json!({ "username": username, "password": "not the password at all" }).to_string(),
        ))
        .unwrap();
    let peer: IpAddr = peer.parse().unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 40000)));
    router.clone().oneshot(request).await.unwrap()
}

#[test]
fn public_addresses_are_https_hosts_only() {
    assert_eq!(
        PublicAddress::parse("https://Photos.Example/").unwrap().host,
        "photos.example"
    );
    assert_eq!(
        PublicAddress::parse("https://photos.example:443").unwrap().host,
        "photos.example"
    );
    assert_eq!(
        PublicAddress::parse("https://photos.example:8443").unwrap().origin(),
        "https://photos.example:8443"
    );
    for bad in [
        "http://photos.example",
        "https://",
        "https://photos.example/app",
        "photos.example",
        "https://a b",
    ] {
        assert!(PublicAddress::parse(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn the_public_address_is_served_with_secure_cookies() {
    let data = tempfile::tempdir().unwrap();
    let router = remote_router(data.path()).await;

    // The first administrator, through the public address.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/setup")
        .header(header::HOST, PUBLIC)
        .header(header::ORIGIN, format!("https://{PUBLIC}"))
        .header(REQUEST_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "setup_token": SETUP, "username": "anna", "display_name": "Anna", "password": "anna's long password" })
                .to_string(),
        ))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("; Secure"), "{cookie}");
    assert_eq!(
        response.headers()[header::STRICT_TRANSPORT_SECURITY].to_str().unwrap(),
        "max-age=31536000"
    );

    // Another host name or an http origin is refused.
    let request = Request::builder()
        .uri("/api/v1/health")
        .header(header::HOST, "evil.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        router.clone().oneshot(request).await.unwrap().status(),
        StatusCode::MISDIRECTED_REQUEST
    );
    let request = Request::builder()
        .method(Method::DELETE)
        .uri("/api/v1/session")
        .header(header::HOST, PUBLIC)
        .header(header::ORIGIN, format!("http://{PUBLIC}"))
        .header(REQUEST_HEADER, "1")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        router.clone().oneshot(request).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    // Health checks from inside the container name 127.0.0.1.
    let request = Request::builder()
        .uri("/api/v1/health")
        .header(header::HOST, "127.0.0.1:8787")
        .body(Body::empty())
        .unwrap();
    assert_eq!(router.clone().oneshot(request).await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn only_a_trusted_proxy_names_the_client() {
    let data = tempfile::tempdir().unwrap();
    let router = remote_router(data.path()).await;
    // Behind the proxy, each client has its own limit. Each attempt names
    // another account, so only the limit per address applies.
    let mut last = StatusCode::OK;
    for i in 0..21 {
        last = sign_in(&router, PROXY, Some("198.51.100.1, 203.0.113.5"), &format!("a{i}"))
            .await
            .status();
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    let other = sign_in(&router, PROXY, Some("203.0.113.6"), "b").await.status();
    assert_eq!(
        other,
        StatusCode::UNAUTHORIZED,
        "another client behind the proxy is not limited"
    );

    // A forged header from anyone else is ignored: the peer counts.
    for i in 0..21 {
        last = sign_in(
            &router,
            "192.0.2.7",
            Some(&format!("203.0.113.{}", 100 + i)),
            &format!("c{i}"),
        )
        .await
        .status();
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

/// API negotiation (API-04, ADR 0059): health states what is offered; a
/// client that needs more is refused with a plain message.
#[tokio::test]
async fn clients_needing_a_newer_api_are_refused_plainly() {
    use http_body_util::BodyExt;
    let data = tempfile::tempdir().unwrap();
    let router = remote_router(data.path()).await;
    let get = |path: &'static str, api: Option<&'static str>| {
        let router = router.clone();
        async move {
            let mut request = Request::builder().uri(path).header(header::HOST, PUBLIC);
            if let Some(api) = api {
                request = request.header("x-imgstow-api", api);
            }
            let response = router.oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
            let status = response.status();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default(),
            )
        }
    };

    let (status, health) = get("/api/v1/health", Some("9.9")).await;
    assert_eq!(status, StatusCode::OK, "health answers every client");
    assert_eq!(health["api_versions"], json!(["1"]));
    let revision = health["api_revision"].as_u64().unwrap();

    // The same or an older revision is served (here: needs a session).
    for api in ["1.0", "1.1"] {
        let (status, _) = get("/api/v1/libraries", Some(api)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{api}");
    }
    let (status, _) = get("/api/v1/libraries", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let newer: &'static str = Box::leak(format!("1.{}", revision + 1).into_boxed_str());
    for api in [newer, "2.0", "one", "1.x"] {
        let (status, body) = get("/api/v1/libraries", Some(api)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{api}");
        assert_eq!(body["error"]["code"], "incompatible_client", "{api}");
    }
    let (_, body) = get("/api/v1/libraries", Some(newer)).await;
    assert!(body["error"]["message"].as_str().unwrap().contains("update the server"));
}

/// A health request from `peer`, optionally through the proxy for `forwarded`.
async fn health(router: &Router, peer: &str, forwarded: Option<&str>) -> axum::response::Response {
    let mut request = Request::builder().uri("/api/v1/health").header(header::HOST, PUBLIC);
    if let Some(forwarded) = forwarded {
        request = request.header("x-forwarded-for", forwarded);
    }
    let mut request = request.body(Body::empty()).unwrap();
    let peer: IpAddr = peer.parse().unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 40000)));
    router.clone().oneshot(request).await.unwrap()
}

/// Requests per client address (ADR 0071): after the burst a client gets
/// 429 with Retry-After; other clients, clients behind the proxy and this
/// machine are not affected.
#[tokio::test]
async fn each_client_address_has_its_own_request_limit() {
    let data = tempfile::tempdir().unwrap();
    // 30 a minute: 10 at once, then one every two seconds.
    let router = remote_router_limited(data.path(), Some(RequestLimit::per_minute(30))).await;
    for _ in 0..10 {
        assert_eq!(health(&router, "192.0.2.7", None).await.status(), StatusCode::OK);
    }
    let refused = health(&router, "192.0.2.7", None).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry: u64 = refused.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=2).contains(&retry), "Retry-After {retry}");
    assert_eq!(refused.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    use http_body_util::BodyExt;
    let body: serde_json::Value =
        serde_json::from_slice(&refused.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["error"]["code"], "too_many_requests");

    // Another address, and every client behind the trusted proxy, has its own bucket.
    assert_eq!(health(&router, "192.0.2.8", None).await.status(), StatusCode::OK);
    for _ in 0..10 {
        assert_eq!(
            health(&router, PROXY, Some("203.0.113.5")).await.status(),
            StatusCode::OK
        );
    }
    assert_eq!(
        health(&router, PROXY, Some("203.0.113.5")).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        health(&router, PROXY, Some("203.0.113.6")).await.status(),
        StatusCode::OK
    );
    // A forged header from anyone else does not buy a new bucket.
    assert_eq!(
        health(&router, "192.0.2.7", Some("203.0.113.99")).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    // This machine is never limited.
    for _ in 0..50 {
        assert_eq!(health(&router, "127.0.0.1", None).await.status(), StatusCode::OK);
    }

    // Without a limit (the proxy limits), nobody is refused.
    let data = tempfile::tempdir().unwrap();
    let open = remote_router_limited(data.path(), None).await;
    for _ in 0..50 {
        assert_eq!(health(&open, "192.0.2.7", None).await.status(), StatusCode::OK);
    }
}
