//! Server accounts over HTTP (IAM-01.2, IAM-01.5, ADR 0054): the one-time
//! setup of the first administrator, sign-in with a user name and password,
//! cookie flags, rotation, revocation, password changes, account management
//! by administrators only, and the limits on failed sign-ins.

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use imgstow_api::security::REQUEST_HEADER;
use imgstow_api::{AccessKey, SecurityConfig, router};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::model::{ExtractedMetadata, ToolStatus};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::MediaFormat;
use imgstow_storage::FilesystemStorage;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tower::ServiceExt;

const SETUP: &str = "setup-token-0123456789abcdef0123456789";
const HOST: &str = "127.0.0.1:8787";
const ORIGIN: &str = "http://127.0.0.1:8787";
const ANNA: &str = "anna's long password";
const BEN: &str = "ben's long password";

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

struct Env {
    _data: tempfile::TempDir,
    router: Router,
}

async fn env(policy: SessionPolicy) -> Env {
    let data = tempfile::tempdir().unwrap();
    let catalog = SqliteCatalog::open(&data.path().join("db")).await.unwrap();
    let app = App::new(
        Arc::new(catalog),
        Arc::new(FilesystemStorage::new()),
        Arc::new(NoMetadata),
        Arc::new(NoRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 1,
            scan_concurrency: 1,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let security = SecurityConfig::loopback(HOST.parse().unwrap(), AccessKey::generate())
        .with_accounts(Some(AccessKey::from_secret(SETUP).unwrap()), policy);
    Env {
        _data: data,
        router: router(app, security),
    }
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
    /// The session cookie (`name=value`) the reply sets.
    fn cookie(&self) -> String {
        self.headers
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .expect("a session cookie")
            .to_owned()
    }
}

async fn send(router: &Router, method: Method, uri: &str, cookie: Option<&str>, body: Option<Value>) -> Reply {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(REQUEST_HEADER, "1")
        .header(header::USER_AGENT, "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes().to_vec();
    Reply { status, headers, body }
}

async fn get(env: &Env, uri: &str, cookie: Option<&str>) -> Reply {
    send(&env.router, Method::GET, uri, cookie, None).await
}

async fn post(env: &Env, uri: &str, cookie: Option<&str>, body: Value) -> Reply {
    send(&env.router, Method::POST, uri, cookie, Some(body)).await
}

async fn set_up(env: &Env) -> String {
    let reply = post(
        env,
        "/api/v1/setup",
        None,
        json!({ "setup_token": SETUP, "username": "Anna", "display_name": "Anna", "password": ANNA }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());
    reply.cookie()
}

async fn sign_in(env: &Env, username: &str, password: &str) -> Reply {
    post(
        env,
        "/api/v1/session",
        None,
        json!({ "username": username, "password": password }),
    )
    .await
}

#[tokio::test]
async fn the_first_administrator_is_created_once_with_the_setup_token() {
    let env = env(SessionPolicy::default()).await;
    let state = get(&env, "/api/v1/session", None).await.json();
    assert_eq!(state["method"], "accounts");
    assert_eq!(state["setup_required"], true);
    assert_eq!(state["authenticated"], false);
    // Nothing else is reachable, and the access key does not exist here.
    assert_eq!(
        get(&env, "/api/v1/libraries", None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let key = post(&env, "/api/v1/session", None, json!({ "access_key": SETUP })).await;
    assert_eq!(key.status, StatusCode::BAD_REQUEST);

    let wrong = post(
        &env,
        "/api/v1/setup",
        None,
        json!({ "setup_token": "x".repeat(40), "username": "eve", "display_name": "Eve", "password": ANNA }),
    )
    .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let short = post(
        &env,
        "/api/v1/setup",
        None,
        json!({ "setup_token": SETUP, "username": "anna", "display_name": "Anna", "password": "short" }),
    )
    .await;
    assert_eq!(short.status, StatusCode::BAD_REQUEST);

    let reply = post(
        &env,
        "/api/v1/setup",
        None,
        json!({ "setup_token": SETUP, "username": "Anna", "display_name": "Anna", "password": ANNA }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let user = reply.json();
    assert_eq!(
        (user["username"].as_str(), user["is_admin"].as_bool()),
        (Some("Anna"), Some(true))
    );
    assert!(user.get("password_hash").is_none());
    let set_cookie = reply.headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    for flag in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=2592000"] {
        assert!(set_cookie.contains(flag), "{set_cookie}");
    }
    let cookie = reply.cookie();
    let me = get(&env, "/api/v1/account", Some(&cookie)).await.json();
    assert_eq!(me["username"], "Anna");

    // Once only, also with the right token.
    let again = post(
        &env,
        "/api/v1/setup",
        None,
        json!({ "setup_token": SETUP, "username": "eve", "display_name": "Eve", "password": ANNA }),
    )
    .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let state = get(&env, "/api/v1/session", Some(&cookie)).await.json();
    assert_eq!(state["setup_required"], false);
    assert_eq!(state["user"]["username"], "Anna");
}

#[tokio::test]
async fn accounts_sign_in_rotate_and_sign_out() {
    let env = env(SessionPolicy::default()).await;
    let first = set_up(&env).await;

    let wrong = sign_in(&env, "anna", "not anna's password").await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let unknown = sign_in(&env, "nobody", ANNA).await;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.json()["error"]["message"], unknown.json()["error"]["message"]);

    // The user name is not case-sensitive.
    let second = sign_in(&env, "ANNA", ANNA).await;
    assert_eq!(second.status, StatusCode::NO_CONTENT);
    let second = second.cookie();
    assert_ne!(second, first);

    // Signing in again from a browser with a session ends that session.
    let rotated = send(
        &env.router,
        Method::POST,
        "/api/v1/session",
        Some(&second),
        Some(json!({ "username": "anna", "password": ANNA })),
    )
    .await;
    assert_eq!(rotated.status, StatusCode::NO_CONTENT);
    let third = rotated.cookie();
    assert_eq!(
        get(&env, "/api/v1/account", Some(&second)).await.status,
        StatusCode::UNAUTHORIZED
    );

    let sessions = get(&env, "/api/v1/account/sessions", Some(&third)).await.json();
    let sessions = sessions.as_array().unwrap();
    assert_eq!(sessions.len(), 2, "{sessions:?}");
    assert_eq!(sessions.iter().filter(|s| s["current"] == true).count(), 1);
    assert!(sessions.iter().all(|s| s["client"] == "Firefox on Linux"));
    // Ending the first session from the third.
    let other = sessions.iter().find(|s| s["current"] == false).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ended = send(
        &env.router,
        Method::DELETE,
        &format!("/api/v1/account/sessions/{other}"),
        Some(&third),
        None,
    )
    .await;
    assert_eq!(ended.status, StatusCode::NO_CONTENT);
    assert_eq!(
        get(&env, "/api/v1/account", Some(&first)).await.status,
        StatusCode::UNAUTHORIZED
    );

    let out = send(&env.router, Method::DELETE, "/api/v1/session", Some(&third), None).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert_eq!(
        get(&env, "/api/v1/account", Some(&third)).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn only_administrators_manage_accounts() {
    let env = env(SessionPolicy::default()).await;
    let anna = set_up(&env).await;
    let created = post(
        &env,
        "/api/v1/users",
        Some(&anna),
        json!({ "username": "ben", "display_name": "Ben", "password": BEN }),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let ben_id = created.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(created.json()["is_admin"], false);
    let taken = post(
        &env,
        "/api/v1/users",
        Some(&anna),
        json!({ "username": "BEN", "display_name": "Other Ben", "password": BEN }),
    )
    .await;
    assert_eq!(taken.status, StatusCode::CONFLICT);

    let ben = sign_in(&env, "ben", BEN).await.cookie();
    assert_eq!(
        get(&env, "/api/v1/users", Some(&ben)).await.status,
        StatusCode::FORBIDDEN
    );
    let promote = send(
        &env.router,
        Method::PATCH,
        &format!("/api/v1/users/{ben_id}"),
        Some(&ben),
        Some(json!({ "revision": 1, "is_admin": true })),
    )
    .await;
    assert_eq!(promote.status, StatusCode::FORBIDDEN);
    let create = post(
        &env,
        "/api/v1/users",
        Some(&ben),
        json!({ "username": "eve", "display_name": "Eve", "password": BEN }),
    )
    .await;
    assert_eq!(create.status, StatusCode::FORBIDDEN);
    // A backup holds every account's password hash: administrators only (ADR 0061).
    let backups = tempfile::tempdir().unwrap();
    let backup = post(&env, "/api/v1/backups", Some(&ben), json!({ "target": backups.path() })).await;
    assert_eq!(backup.status, StatusCode::FORBIDDEN);
    assert_eq!(std::fs::read_dir(backups.path()).unwrap().count(), 0);

    let users = get(&env, "/api/v1/users", Some(&anna)).await.json();
    let names: Vec<&str> = users
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Anna", "ben"]);

    // The last enabled administrator stays one.
    let anna_id = get(&env, "/api/v1/account", Some(&anna)).await.json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let demote = send(
        &env.router,
        Method::PATCH,
        &format!("/api/v1/users/{anna_id}"),
        Some(&anna),
        Some(json!({ "revision": 1, "is_admin": false })),
    )
    .await;
    assert_eq!(demote.status, StatusCode::CONFLICT);
    let disable_self = send(
        &env.router,
        Method::PATCH,
        &format!("/api/v1/users/{anna_id}"),
        Some(&anna),
        Some(json!({ "revision": 1, "disabled": true })),
    )
    .await;
    assert_eq!(disable_self.status, StatusCode::CONFLICT);

    // Disabling ends the account's sessions and its sign-in.
    let disabled = send(
        &env.router,
        Method::PATCH,
        &format!("/api/v1/users/{ben_id}"),
        Some(&anna),
        Some(json!({ "revision": 1, "disabled": true })),
    )
    .await;
    assert_eq!(disabled.status, StatusCode::OK, "{:?}", disabled.json());
    assert_eq!(disabled.json()["disabled"], true);
    assert_eq!(
        get(&env, "/api/v1/account", Some(&ben)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(sign_in(&env, "ben", BEN).await.status, StatusCode::UNAUTHORIZED);
    let stale = send(
        &env.router,
        Method::PATCH,
        &format!("/api/v1/users/{ben_id}"),
        Some(&anna),
        Some(json!({ "revision": 1, "disabled": false })),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "an old revision");
    let enabled = send(
        &env.router,
        Method::PATCH,
        &format!("/api/v1/users/{ben_id}"),
        Some(&anna),
        Some(json!({ "revision": 2, "disabled": false })),
    )
    .await;
    assert_eq!(enabled.status, StatusCode::OK);

    // A reset password works, the old one and the old sessions do not.
    let ben = sign_in(&env, "ben", BEN).await.cookie();
    let reset = send(
        &env.router,
        Method::PUT,
        &format!("/api/v1/users/{ben_id}/password"),
        Some(&anna),
        Some(json!({ "new_password": "a new password for ben" })),
    )
    .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT);
    assert_eq!(
        get(&env, "/api/v1/account", Some(&ben)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(sign_in(&env, "ben", BEN).await.status, StatusCode::UNAUTHORIZED);
    let ben = sign_in(&env, "ben", "a new password for ben").await.cookie();
    let revoked = send(
        &env.router,
        Method::DELETE,
        &format!("/api/v1/users/{ben_id}/sessions"),
        Some(&anna),
        None,
    )
    .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    assert_eq!(
        get(&env, "/api/v1/account", Some(&ben)).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_changed_password_ends_the_other_sessions() {
    let env = env(SessionPolicy::default()).await;
    let here = set_up(&env).await;
    let elsewhere = sign_in(&env, "anna", ANNA).await.cookie();
    let wrong = send(
        &env.router,
        Method::PUT,
        "/api/v1/account/password",
        Some(&here),
        Some(json!({ "current_password": "not the password", "new_password": "a brand new password" })),
    )
    .await;
    assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    let changed = send(
        &env.router,
        Method::PUT,
        "/api/v1/account/password",
        Some(&here),
        Some(json!({ "current_password": ANNA, "new_password": "a brand new password" })),
    )
    .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT);
    assert_eq!(get(&env, "/api/v1/account", Some(&here)).await.status, StatusCode::OK);
    assert_eq!(
        get(&env, "/api/v1/account", Some(&elsewhere)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(sign_in(&env, "anna", ANNA).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        sign_in(&env, "anna", "a brand new password").await.status,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn repeated_failures_lock_the_account_for_a_while() {
    let env = env(SessionPolicy::default()).await;
    set_up(&env).await;
    for _ in 0..10 {
        assert_eq!(
            sign_in(&env, "anna", "wrong password!").await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    // Now even the right password waits, and the reply says why.
    let locked = sign_in(&env, "anna", ANNA).await;
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(locked.json()["error"]["code"], "too_many_requests");
}

#[tokio::test]
async fn sessions_end_after_their_idle_time() {
    let env = env(SessionPolicy {
        idle: time::Duration::seconds(1),
        absolute: time::Duration::hours(1),
    })
    .await;
    let cookie = set_up(&env).await;
    assert_eq!(get(&env, "/api/v1/account", Some(&cookie)).await.status, StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    assert_eq!(
        get(&env, "/api/v1/account", Some(&cookie)).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Ended sessions are gone, not just refused.
    assert_eq!(
        get(&env, "/api/v1/account", Some(&cookie)).await.status,
        StatusCode::UNAUTHORIZED
    );
}
