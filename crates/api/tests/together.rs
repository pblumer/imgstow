//! Several people in one library at the same time (DEP-02, API-02, ADR
//! 0060): Anna (administrator), Ben (editor) and Cleo (viewer) change the
//! same media at once, follow each other's changes as events, and a member
//! who leaves stops receiving them.

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use imgstow_api::security::REQUEST_HEADER;
use imgstow_api::{AccessKey, SecurityConfig, router};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::model::{ExtractedMetadata, PageStart, TimelineFilter, ToolStatus};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{JobStatus, LibraryId, MediaFormat};
use imgstow_storage::FilesystemStorage;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const SETUP: &str = "setup-token-0123456789abcdef0123456789";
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
    async fn render(&self, _file: &Path, _format: MediaFormat, _edge: u32, output: &Path) -> AppResult<()> {
        tokio::fs::write(output, b"\xff\xd8thumb")
            .await
            .map_err(AppError::internal)
    }
    async fn tools(&self) -> Vec<ToolStatus> {
        Vec::new()
    }
}

fn request(method: &str, uri: &str, cookie: &str, body: Option<&Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(REQUEST_HEADER, "1")
        .header(header::COOKIE, cookie);
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap()
}

async fn send(router: &Router, method: &str, uri: &str, cookie: &str, body: Option<Value>) -> (StatusCode, Value) {
    let response = router
        .clone()
        .oneshot(request(method, uri, cookie, body.as_ref()))
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn cookie_of(response: &axum::http::Response<Body>) -> String {
    let value = response.headers()[header::SET_COOKIE].to_str().unwrap();
    value.split(';').next().unwrap().to_owned()
}

async fn sign_in(router: &Router, username: &str, password: &str) -> String {
    let body = json!({ "username": username, "password": password });
    let response = router
        .clone()
        .oneshot(request("POST", "/api/v1/session", "", Some(&body)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    cookie_of(&response)
}

/// An open event stream of one person.
struct Events {
    body: Body,
    buffer: String,
}

impl Events {
    async fn open(router: &Router, library: LibraryId, cookie: &str) -> Self {
        let response = router
            .clone()
            .oneshot(request(
                "GET",
                &format!("/api/v1/libraries/{library}/events"),
                cookie,
                None,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        Self {
            body: response.into_body(),
            buffer: String::new(),
        }
    }

    /// The next event other than `job` as (name, data); `None` when the
    /// stream ended, `Some(("timeout", ..))` when nothing came.
    async fn next(&mut self, wait: Duration) -> Option<(String, Value)> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            while let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                let mut name = None;
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        name = Some(v.trim().to_owned());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.trim());
                    }
                }
                match name {
                    Some(name) if name != "job" => {
                        return Some((name, serde_json::from_str(&data).unwrap_or(Value::Null)));
                    }
                    _ => {}
                }
            }
            let frame = match tokio::time::timeout_at(deadline, self.body.frame()).await {
                Err(_) => return Some(("timeout".into(), Value::Null)),
                Ok(None) => return None,
                Ok(Some(frame)) => frame.unwrap(),
            };
            if let Ok(data) = frame.into_data() {
                self.buffer.push_str(&String::from_utf8_lossy(&data));
            }
        }
    }
}

async fn wait(app: &App, job: imgstow_domain::JobId) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let job = app.get_job(job).await.unwrap();
        if !matches!(job.status, JobStatus::Queued | JobStatus::Running) {
            return;
        }
        assert!(Instant::now() < deadline, "job did not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

struct Family {
    _data: tempfile::TempDir,
    _files: tempfile::TempDir,
    router: Router,
    anna: String,
    ben: String,
    cleo: String,
    library: LibraryId,
    assets: Vec<String>,
}

/// Anna's library with Ben as editor and Cleo as viewer, and three photos.
async fn family() -> Family {
    let data = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    for (name, bytes) in [("a.jpg", "one"), ("b.jpg", "two"), ("c.jpg", "three")] {
        std::fs::write(files.path().join(name), bytes).unwrap();
    }
    let catalog = SqliteCatalog::open(&data.path().join("db")).await.unwrap();
    let app = App::new(
        Arc::new(catalog),
        Arc::new(FilesystemStorage::new()),
        Arc::new(NoMetadata),
        Arc::new(StubRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 1,
            scan_concurrency: 2,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let security = SecurityConfig::loopback(HOST.parse().unwrap(), AccessKey::generate())
        .with_accounts(Some(AccessKey::from_secret(SETUP).unwrap()), SessionPolicy::default());
    let router = router(app.clone(), security);

    let setup =
        json!({ "setup_token": SETUP, "username": "anna", "display_name": "Anna", "password": "anna's password" });
    let response = router
        .clone()
        .oneshot(request("POST", "/api/v1/setup", "", Some(&setup)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let anna = cookie_of(&response);
    for (user, name) in [("ben", "Ben"), ("cleo", "Cleo")] {
        let body = json!({ "username": user, "display_name": name, "password": format!("{user}'s password") });
        assert_eq!(
            send(&router, "POST", "/api/v1/users", &anna, Some(body)).await.0,
            StatusCode::CREATED
        );
    }
    let (_, library) = send(
        &router,
        "POST",
        "/api/v1/libraries",
        &anna,
        Some(json!({ "name": "Family" })),
    )
    .await;
    let library: LibraryId = library["id"].as_str().unwrap().parse().unwrap();
    let folder = app
        .add_referenced_folder(library, files.path().to_str().unwrap())
        .await
        .unwrap();
    wait(&app, app.start_scan(folder.id).await.unwrap().id).await;
    let assets: Vec<String> = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap()
        .items
        .iter()
        .map(|a| a.id.to_string())
        .collect();
    assert_eq!(assets.len(), 3);
    let members = format!("/api/v1/libraries/{library}/members");
    for (user, role) in [("ben", "editor"), ("cleo", "viewer")] {
        let body = json!({ "username": user, "role": role });
        assert_eq!(
            send(&router, "PUT", &members, &anna, Some(body)).await.0,
            StatusCode::OK
        );
    }
    let ben = sign_in(&router, "ben", "ben's password").await;
    let cleo = sign_in(&router, "cleo", "cleo's password").await;
    Family {
        _data: data,
        _files: files,
        router,
        anna,
        ben,
        cleo,
        library,
        assets,
    }
}

impl Family {
    async fn revision(&self, asset: &str) -> u64 {
        let (status, body) = send(
            &self.router,
            "GET",
            &format!("/api/v1/assets/{asset}"),
            &self.anna,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        body["revision"].as_u64().unwrap()
    }

    async fn asset(&self, asset: &str, cookie: &str) -> Value {
        send(&self.router, "GET", &format!("/api/v1/assets/{asset}"), cookie, None)
            .await
            .1
    }

    fn change(
        &self,
        cookie: &str,
        asset: &str,
        revision: u64,
        change: Value,
    ) -> impl Future<Output = (StatusCode, Value)> {
        let mut body = change;
        body["items"] = json!([{ "id": asset, "revision": revision }]);
        let uri = format!("/api/v1/libraries/{}/assets/changes", self.library);
        let router = self.router.clone();
        let cookie = cookie.to_owned();
        async move { send(&router, "POST", &uri, &cookie, Some(body)).await }
    }
}

#[tokio::test]
async fn edits_at_the_same_moment_are_never_lost() {
    let family = family().await;
    let asset = family.assets[0].clone();
    let revision = family.revision(&asset).await;

    // Anna and Ben flag the same photo at the same moment, from the same revision.
    let (anna, ben) = tokio::join!(
        family.change(&family.anna, &asset, revision, json!({ "flag": "pick" })),
        family.change(&family.ben, &asset, revision, json!({ "flag": "reject" })),
    );
    assert_eq!(anna.0, StatusCode::OK, "{}", anna.1);
    assert_eq!(ben.0, StatusCode::OK, "{}", ben.1);
    let won: Vec<bool> = [&anna.1, &ben.1]
        .iter()
        .map(|r| r["updated"].as_array().unwrap().len() == 1)
        .collect();
    assert_eq!(
        won.iter().filter(|w| **w).count(),
        1,
        "exactly one wins: {anna:?} {ben:?}"
    );
    let (winner, loser) = if won[0] { (&anna.1, &ben.1) } else { (&ben.1, &anna.1) };
    assert_eq!(
        loser["conflicts"].as_array().unwrap().len(),
        1,
        "the other sees a conflict"
    );
    let stored = family.asset(&asset, &family.anna).await;
    let expected = if won[0] { "pick" } else { "reject" };
    assert_eq!(stored["flag"], expected, "the winner's change is stored");
    assert_eq!(stored["revision"], winner["updated"][0]["revision"]);

    // The one who lost decides again on the current revision: nothing is lost.
    let current = stored["revision"].as_u64().unwrap();
    let loser_cookie = if won[0] { &family.ben } else { &family.anna };
    let retry = family
        .change(loser_cookie, &asset, current, json!({ "add_tags": ["Holiday"] }))
        .await;
    assert_eq!(retry.1["updated"].as_array().unwrap().len(), 1);
    let stored = family.asset(&asset, &family.anna).await;
    assert_eq!(stored["flag"], expected);
    assert_eq!(stored["tags"], json!(["Holiday"]));
}

#[tokio::test]
async fn many_changes_at_once_are_each_stored_or_reported() {
    let family = family().await;
    // Ten rounds: Anna and Ben each rate every photo from the revision they saw.
    for round in 0..10u64 {
        let mut pending = Vec::new();
        for asset in &family.assets {
            let revision = family.revision(asset).await;
            for (cookie, rating) in [(&family.anna, round % 6), (&family.ben, (round + 1) % 6)] {
                pending.push(family.change(cookie, asset, revision, json!({ "rating": rating })));
            }
        }
        let results = futures_util::future::join_all(pending).await;
        for pair in results.chunks(2) {
            let mut updated = 0;
            for (status, body) in pair {
                assert_eq!(*status, StatusCode::OK, "{body}");
                updated += body["updated"].as_array().unwrap().len();
                assert_eq!(
                    body["updated"].as_array().unwrap().len() + body["conflicts"].as_array().unwrap().len(),
                    1
                );
            }
            assert_eq!(updated, 1, "one of two changes of the same revision wins");
        }
    }
}

#[tokio::test]
async fn everyone_follows_changes_and_personal_marks_stay_private() {
    let family = family().await;
    let mut anna = Events::open(&family.router, family.library, &family.anna).await;
    let mut ben = Events::open(&family.router, family.library, &family.ben).await;
    let mut cleo = Events::open(&family.router, family.library, &family.cleo).await;
    let asset = family.assets[1].clone();

    // Cleo (viewer) rates for herself: nobody is told.
    let revision = family.revision(&asset).await;
    let (status, _) = family
        .change(&family.cleo, &asset, revision, json!({ "rating": 5 }))
        .await;
    assert_eq!(status, StatusCode::OK);

    // Ben (editor) flags: all three hear of it, without anything else first.
    let (status, _) = family
        .change(&family.ben, &asset, revision, json!({ "flag": "pick" }))
        .await;
    assert_eq!(status, StatusCode::OK);
    for events in [&mut anna, &mut ben, &mut cleo] {
        let (name, data) = events.next(Duration::from_secs(5)).await.unwrap();
        assert_eq!(name, "assets");
        assert_eq!(data["ids"], json!([asset]));
    }
    assert_eq!(
        family.asset(&asset, &family.anna).await["rating"],
        0,
        "Cleo's stars are hers"
    );

    // Anna makes Ben a viewer: everyone reloads the libraries.
    let members = format!("/api/v1/libraries/{}/members", family.library);
    let body = json!({ "username": "ben", "role": "viewer" });
    assert_eq!(
        send(&family.router, "PUT", &members, &family.anna, Some(body)).await.0,
        StatusCode::OK
    );
    for events in [&mut anna, &mut ben, &mut cleo] {
        assert_eq!(events.next(Duration::from_secs(5)).await.unwrap().0, "library");
    }
    let (_, libraries) = send(&family.router, "GET", "/api/v1/libraries", &family.ben, None).await;
    assert_eq!(libraries[0]["role"], "viewer");
}

#[tokio::test]
async fn whoever_leaves_the_library_hears_nothing_more() {
    let family = family().await;
    let mut ben = Events::open(&family.router, family.library, &family.ben).await;
    let mut cleo = Events::open(&family.router, family.library, &family.cleo).await;

    // Anna removes Ben; his open stream ends with the next event.
    let ben_id = {
        let (_, members) = send(
            &family.router,
            "GET",
            &format!("/api/v1/libraries/{}/members", family.library),
            &family.anna,
            None,
        )
        .await;
        members
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["username"] == "ben")
            .unwrap()["user_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let uri = format!("/api/v1/libraries/{}/members/{ben_id}", family.library);
    assert_eq!(
        send(&family.router, "DELETE", &uri, &family.anna, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(cleo.next(Duration::from_secs(5)).await.unwrap().0, "library");
    assert!(ben.next(Duration::from_secs(5)).await.is_none(), "Ben's stream ends");

    // A later change reaches Cleo; Ben cannot open a new stream.
    let asset = family.assets[2].clone();
    let revision = family.revision(&asset).await;
    family
        .change(&family.anna, &asset, revision, json!({ "flag": "pick" }))
        .await;
    assert_eq!(cleo.next(Duration::from_secs(5)).await.unwrap().0, "assets");
    let response = family
        .router
        .clone()
        .oneshot(request(
            "GET",
            &format!("/api/v1/libraries/{}/events", family.library),
            &family.ben,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
