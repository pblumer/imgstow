//! Negative access tests (IAM-01.3, ADR 0055; IDOR/BOLA): every route with a
//! library resource in its path is called with the ids of Anna's library by
//! Ben, first as a stranger (not found, as if it did not exist), then as a
//! viewer and as an editor (forbidden where the role lacks the right). Ids of
//! Anna's library in the bodies of Ben's own library are refused too.

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use imgstow_api::authz::{RULES, Rule};
use imgstow_api::security::REQUEST_HEADER;
use imgstow_api::{AccessKey, SecurityConfig, router};
use imgstow_application::access::{LibraryRole, Permission};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::model::{
    AlbumKind, ExtractedMetadata, ImportLayout, KindFilter, PageStart, TimelineFilter, ToolStatus,
};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::smart::SmartRule;
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{EditRecipe, JobStatus, LibraryId, MediaFormat};
use imgstow_storage::FilesystemStorage;
use serde_json::{Value, json};
use std::collections::HashMap;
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

async fn send(router: &Router, method: &str, uri: &str, cookie: &str, body: Option<Value>) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(REQUEST_HEADER, "1")
        .header(header::COOKIE, cookie);
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn cookie_of(response: &axum::http::Response<Body>) -> String {
    response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn sign_in(router: &Router, username: &str, password: &str) -> String {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/session")
        .header(header::HOST, HOST)
        .header(REQUEST_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": username, "password": password }).to_string(),
        ))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    cookie_of(&response)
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

struct World {
    data: tempfile::TempDir,
    files: tempfile::TempDir,
    app: App,
    router: Router,
    anna: String,
    ben: String,
    /// Path parameters naming Anna's resources.
    ids: HashMap<&'static str, String>,
    ben_library: LibraryId,
}

/// Anna's library with one of every resource, and Ben with a library of his own.
async fn world() -> World {
    let data = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    for dir in ["anna", "ben", "card", "anna-managed", "ben-managed", "exports"] {
        std::fs::create_dir_all(files.path().join(dir)).unwrap();
    }
    std::fs::write(files.path().join("anna/a.jpg"), b"anna's photo").unwrap();
    std::fs::write(files.path().join("anna/b.jpg"), b"anna's other photo").unwrap();
    std::fs::write(files.path().join("ben/c.jpg"), b"ben's photo").unwrap();
    std::fs::write(files.path().join("card/d.jpg"), b"a photo on a card").unwrap();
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
            upload_dir: Some(data.path().join("uploads")),
        },
    );
    let security = SecurityConfig::loopback(HOST.parse().unwrap(), AccessKey::generate())
        .with_accounts(Some(AccessKey::from_secret(SETUP).unwrap()), SessionPolicy::default());
    let router = router(app.clone(), security);

    // Anna sets up the server; Ben gets an account.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/setup")
        .header(header::HOST, HOST)
        .header(REQUEST_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "setup_token": SETUP, "username": "anna", "display_name": "Anna", "password": "anna's password" })
                .to_string(),
        ))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let anna = cookie_of(&response);
    let (status, _) = send(
        &router,
        "POST",
        "/api/v1/users",
        &anna,
        Some(json!({ "username": "ben", "display_name": "Ben", "password": "ben's password" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let ben = sign_in(&router, "ben", "ben's password").await;

    // Anna's library, made through the API so that she is its administrator.
    let (_, library) = send(
        &router,
        "POST",
        "/api/v1/libraries",
        &anna,
        Some(json!({ "name": "Anna" })),
    )
    .await;
    let library: LibraryId = library["id"].as_str().unwrap().parse().unwrap();
    let folder = app
        .add_referenced_folder(library, files.path().join("anna").to_str().unwrap())
        .await
        .unwrap();
    wait(&app, app.start_scan(folder.id).await.unwrap().id).await;
    let managed = app
        .add_managed_folder(library, files.path().join("anna-managed").to_str().unwrap())
        .await
        .unwrap();
    let assets = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap()
        .items;
    assert_eq!(assets.len(), 2);
    let asset = assets[0].id;
    let album = app
        .create_album(library, None, AlbumKind::Album, "Holidays")
        .await
        .unwrap();
    let link = app
        .create_share_link(
            imgstow_application::accounts::Actor::Local,
            album.id,
            imgstow_application::share::NewShareLink {
                expires_in_days: 7,
                allow_download: false,
                show_location: false,
            },
        )
        .await
        .unwrap();
    let smart = app
        .create_smart_album(
            library,
            "Photos",
            SmartRule {
                kind: Some(KindFilter::Photos),
                ..SmartRule::default()
            },
        )
        .await
        .unwrap();
    let variant = app.create_edit_variant(asset, "Warm", None).await.unwrap();
    let import = app
        .create_import(
            library,
            files.path().join("card").to_str().unwrap(),
            managed.id,
            ImportLayout::Flat,
        )
        .await
        .unwrap();
    wait(&app, import.plan_job_id.unwrap()).await;
    let export = app
        .start_export(library, files.path().join("exports").to_str().unwrap(), false, false)
        .await
        .unwrap();
    let transfer = app
        .create_transfer(
            library,
            imgstow_application::transfer::TransferRequest {
                assets: vec![asset],
                from_root: None,
                target: managed.id,
                mode: Default::default(),
            },
        )
        .await
        .unwrap();
    let upload = app.create_upload(library, managed.id).await.unwrap();
    let preset = app.create_edit_preset("Bright", &EditRecipe::default()).await.unwrap();
    let job = app.list_jobs(library, 10).await.unwrap()[0].id;

    // Ben's own library.
    let (_, own) = send(
        &router,
        "POST",
        "/api/v1/libraries",
        &ben,
        Some(json!({ "name": "Ben" })),
    )
    .await;
    let ben_library: LibraryId = own["id"].as_str().unwrap().parse().unwrap();

    let ids = HashMap::from([
        ("library_id", library.to_string()),
        ("asset_id", asset.to_string()),
        ("album_id", album.id.to_string()),
        ("smart_album_id", smart.id.to_string()),
        ("job_id", job.to_string()),
        ("import_id", import.id.to_string()),
        ("export_id", export.id.to_string()),
        ("transfer_id", transfer.id.to_string()),
        ("upload_id", upload.id.to_string()),
        ("folder_id", folder.id.to_string()),
        ("variant_id", variant.id.to_string()),
        ("preset_id", preset.id.to_string()),
        ("share_link_id", link.link.id.to_string()),
        ("user_id", "0190b7e4-0000-7000-8000-000000000000".to_owned()),
        ("name", "x.jpg".to_owned()),
    ]);
    World {
        data,
        files,
        app,
        router,
        anna,
        ben,
        ids,
        ben_library,
    }
}

/// The routes of library resources, with Anna's ids filled in.
fn library_routes(world: &World) -> Vec<(&'static str, String, Permission)> {
    RULES
        .iter()
        .filter_map(|(method, path, rule)| {
            let Rule::In(permission) = rule else {
                return None;
            };
            let mut uri = format!("/api/v1{path}");
            for (name, value) in &world.ids {
                uri = uri.replace(&format!("{{{name}}}"), value);
            }
            assert!(!uri.contains('{'), "no id for {uri}");
            Some((*method, uri, *permission))
        })
        .collect()
}

fn body_for(method: &str) -> Option<Value> {
    (method != "GET" && method != "DELETE").then(|| json!({}))
}

#[tokio::test]
async fn strangers_find_nothing_of_other_libraries() {
    let world = world().await;
    let (_, libraries) = send(&world.router, "GET", "/api/v1/libraries", &world.ben, None).await;
    let names: Vec<&str> = libraries
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Ben"], "Ben sees only his own library");
    assert_eq!(libraries[0]["role"], "admin");

    let routes = library_routes(&world);
    assert!(routes.len() > 90, "{} routes", routes.len());
    for (method, uri, _) in &routes {
        let (status, body) = send(&world.router, method, uri, &world.ben, body_for(method)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {body}");
        assert!(
            body["error"]["message"]
                .as_str()
                .is_some_and(|m| m.ends_with("not found or not visible to this account")),
            "{method} {uri}: {body}"
        );
    }
    // Nothing of Anna's changed or disappeared.
    let anna = world.ids["library_id"].parse().unwrap();
    let page = world
        .app
        .list_assets(anna, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 2);
    assert!(world.files.path().join("anna/a.jpg").exists());
}

#[tokio::test]
async fn roles_get_exactly_their_rights() {
    let world = world().await;
    let library = &world.ids["library_id"];
    for role in [LibraryRole::Viewer, LibraryRole::Editor] {
        let (status, member) = send(
            &world.router,
            "PUT",
            &format!("/api/v1/libraries/{library}/members"),
            &world.anna,
            Some(json!({ "username": "ben", "role": role.as_str() })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{member}");
        let (_, libraries) = send(&world.router, "GET", "/api/v1/libraries", &world.ben, None).await;
        let shared = libraries
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == library.as_str())
            .unwrap();
        assert_eq!(shared["role"], role.as_str());

        // Deletions last, so the other routes still find what they name.
        let mut routes = library_routes(&world);
        routes.sort_by_key(|(method, _, _)| *method == "DELETE");
        for (method, uri, permission) in routes {
            if uri.contains("/members/") || uri.ends_with("/events") {
                // Leaving or removing others: see the members test. The
                // event stream of an allowed member never ends.
                continue;
            }
            let (status, body) = send(&world.router, method, &uri, &world.ben, body_for(method)).await;
            if role.allows(permission) {
                // Past the access check; the handler may still say no (a
                // missing body, a photo that is no video, a deleted album).
                assert_ne!(status, StatusCode::FORBIDDEN, "{role:?} {method} {uri}: {body}");
                assert!(
                    !body["error"]["message"]
                        .as_str()
                        .is_some_and(|m| m.ends_with("not found or not visible to this account")),
                    "{role:?} {method} {uri}: {body}"
                );
            } else {
                assert_eq!(status, StatusCode::FORBIDDEN, "{role:?} {method} {uri}: {body}");
            }
        }
    }
}

#[tokio::test]
async fn ids_of_other_libraries_in_bodies_are_refused() {
    let world = world().await;
    let own = world.ben_library.to_string();
    let asset = &world.ids["asset_id"];
    let album = &world.ids["album_id"];
    let anna_folder = &world.ids["folder_id"];
    let ben_managed = world
        .app
        .add_managed_folder(
            world.ben_library,
            world.files.path().join("ben-managed").to_str().unwrap(),
        )
        .await
        .unwrap()
        .id
        .to_string();
    let (_, ben_album) = send(
        &world.router,
        "POST",
        &format!("/api/v1/libraries/{own}/albums"),
        &world.ben,
        Some(json!({ "name": "Mine", "kind": "album" })),
    )
    .await;
    let ben_album = ben_album["id"].as_str().unwrap().to_owned();
    let version = json!([{ "id": asset, "revision": 1 }]);
    let attempts: Vec<(&str, String, Value)> = vec![
        (
            "POST",
            format!("/api/v1/libraries/{own}/assets/changes"),
            json!({ "items": version, "rating": 1 }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/trash"),
            json!({ "ids": [asset] }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/trash/restore"),
            json!({ "ids": [asset] }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/trash/purge"),
            json!({ "ids": [asset], "delete_files": true }),
        ),
        (
            "POST",
            format!("/api/v1/albums/{ben_album}/items"),
            json!({ "add": [asset] }),
        ),
        (
            "POST",
            format!("/api/v1/albums/{ben_album}/order"),
            json!({ "revision": 1, "items": [asset] }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/albums"),
            json!({ "name": "Inside Anna's", "kind": "album", "parent_id": album }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/transfers"),
            json!({ "assets": [asset], "target": ben_managed }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/transfers"),
            json!({ "from_root": anna_folder, "target": ben_managed }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/imports"),
            json!({ "source": world.files.path().join("card"), "target_root_id": world.ids["folder_id"] }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/uploads"),
            json!({ "target_root_id": anna_folder }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/offline/pins"),
            json!({ "assets": [asset], "pinned": true }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/photo-exports"),
            json!({
                "items": [{ "asset": asset }],
                "parent": world.files.path().join("exports"),
                "encoding": { "format": "jpeg", "quality": 80, "sixteen_bit": false },
            }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/edit-presets/{}/apply", world.ids["preset_id"]),
            json!({ "assets": [asset], "variant_name": "Bright" }),
        ),
        (
            "POST",
            format!("/api/v1/libraries/{own}/duplicates/resolve"),
            json!({ "decisions": [{ "sha256": "0".repeat(64), "keep": asset, "trash": [asset] }] }),
        ),
    ];
    for (method, uri, body) in attempts {
        let (status, reply) = send(&world.router, method, &uri, &world.ben, Some(body)).await;
        // Refused, or accepted without effect (an album reports the
        // media it did not know as missing).
        let without_effect = reply["missing"].as_array().is_some_and(|m| m.len() == 1)
            && reply["added"].as_u64().unwrap_or(0) == 0
            && reply["updated"].as_array().is_none_or(Vec::is_empty)
            || reply["changed"] == 0
            || reply["count"] == 0 && uri.ends_with("/order");
        assert!(
            !status.is_success() || without_effect,
            "{method} {uri} accepted an id of another library: {status} {reply}"
        );
    }
    // Anna's media are untouched.
    let anna = world.ids["library_id"].parse().unwrap();
    let page = world
        .app
        .list_assets(anna, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 2);
    assert!(page.items.iter().all(|a| a.rating == 0), "{:?}", page.items);
}

#[tokio::test]
async fn every_library_keeps_an_administrator_and_members_can_leave() {
    let world = world().await;
    let library = &world.ids["library_id"];
    let members = format!("/api/v1/libraries/{library}/members");
    let (status, _) = send(
        &world.router,
        "PUT",
        &members,
        &world.anna,
        Some(json!({ "username": "ben", "role": "editor" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // An editor does not manage members.
    let (status, _) = send(
        &world.router,
        "PUT",
        &members,
        &world.ben,
        Some(json!({ "username": "ben", "role": "admin" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, list) = send(&world.router, "GET", &members, &world.ben, None).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    let anna_id = list.iter().find(|m| m["username"] == "anna").unwrap()["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ben_id = list.iter().find(|m| m["username"] == "ben").unwrap()["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Removing others needs the administrator; the last one stays.
    let (status, _) = send(
        &world.router,
        "DELETE",
        &format!("{members}/{anna_id}"),
        &world.ben,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(
        &world.router,
        "PUT",
        &members,
        &world.anna,
        Some(json!({ "username": "anna", "role": "viewer" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = send(
        &world.router,
        "DELETE",
        &format!("{members}/{anna_id}"),
        &world.anna,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Ben leaves on his own.
    let (status, _) = send(
        &world.router,
        "DELETE",
        &format!("{members}/{ben_id}"),
        &world.ben,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&world.router, "GET", &members, &world.ben, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Unknown accounts cannot be added.
    let (status, _) = send(
        &world.router,
        "PUT",
        &members,
        &world.anna,
        Some(json!({ "username": "nobody", "role": "viewer" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Personal marks (IAM-01.4, ADR 0056): a viewer's stars and favourite stay
/// its own; an editor's also set the shared marks, which others see until
/// they set their own.
#[tokio::test]
async fn stars_and_favourites_are_personal() {
    let world = world().await;
    let library = &world.ids["library_id"];
    let asset = world.ids["asset_id"].clone();
    let members = format!("/api/v1/libraries/{library}/members");
    let changes = format!("/api/v1/libraries/{library}/assets/changes");
    let assets = format!("/api/v1/libraries/{library}/assets");
    let detail = format!("/api/v1/assets/{asset}");
    let set_role = |role: &'static str| {
        send(
            &world.router,
            "PUT",
            &members,
            &world.anna,
            Some(json!({ "username": "ben", "role": role })),
        )
    };
    let marks = |cookie: &str| {
        let cookie = cookie.to_owned();
        let detail = detail.clone();
        let router = world.router.clone();
        async move {
            let (status, body) = send(&router, "GET", &detail, &cookie, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            (
                body["rating"].as_u64().unwrap(),
                body["favorite"].as_bool().unwrap(),
                body["revision"].as_u64().unwrap(),
            )
        }
    };
    let favourites = |cookie: &str| {
        let cookie = cookie.to_owned();
        let uri = format!("{assets}?favorite=true");
        let router = world.router.clone();
        async move {
            let (_, body) = send(&router, "GET", &uri, &cookie, None).await;
            body["items"].as_array().unwrap().len()
        }
    };
    let (_, _, revision) = marks(&world.anna).await;

    // Ben as viewer: his marks are his own, the medium is unchanged.
    assert_eq!(set_role("viewer").await.0, StatusCode::OK);
    let (status, body) = send(
        &world.router,
        "POST",
        &changes,
        &world.ben,
        Some(json!({ "items": [{ "id": asset, "revision": revision }], "rating": 4, "favorite": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["updated"].as_array().unwrap().len(), 1);
    assert_eq!(marks(&world.ben).await, (4, true, revision));
    assert_eq!(marks(&world.anna).await, (0, false, revision));
    assert_eq!(favourites(&world.ben).await, 1);
    assert_eq!(favourites(&world.anna).await, 0);
    let (_, page) = send(
        &world.router,
        "GET",
        &format!("{assets}?min_rating=4"),
        &world.anna,
        None,
    )
    .await;
    assert!(page["items"].as_array().unwrap().is_empty(), "{page}");
    // Flags and tags are the library's: not for viewers.
    let (status, _) = send(
        &world.router,
        "POST",
        &changes,
        &world.ben,
        Some(json!({ "items": [{ "id": asset, "revision": revision }], "flag": "pick" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Ben as editor: his stars also become the shared ones Anna sees.
    assert_eq!(set_role("editor").await.0, StatusCode::OK);
    let (status, body) = send(
        &world.router,
        "POST",
        &changes,
        &world.ben,
        Some(json!({ "items": [{ "id": asset, "revision": revision }], "rating": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (rating, favorite, after) = marks(&world.ben).await;
    assert_eq!((rating, favorite), (2, true), "his favourite stays his own");
    assert!(after > revision);
    assert_eq!(marks(&world.anna).await, (2, false, after));

    // Anna's own stars from now on are hers; Ben keeps his.
    let (status, _) = send(
        &world.router,
        "POST",
        &changes,
        &world.anna,
        Some(json!({ "items": [{ "id": asset, "revision": after }], "rating": 5 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(marks(&world.anna).await.0, 5);
    assert_eq!(marks(&world.ben).await.0, 2);
}

// ----- share links (IAM-01.4, ADR 0057) --------------------------------------------

/// A visitor's request: no session, only the share cookie if given.
async fn visit(
    router: &Router,
    method: &str,
    uri: &str,
    share: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    send(router, method, uri, share.unwrap_or(""), body).await
}

/// Opens a link as a visitor; returns the status and the share cookie.
async fn open_link(router: &Router, token: &str) -> (StatusCode, Option<String>, String) {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/shared/session")
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(REQUEST_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "token": token }).to_string()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let cookie = (!set_cookie.is_empty()).then(|| set_cookie.split(';').next().unwrap().to_owned());
    (status, cookie, set_cookie)
}

async fn make_link(world: &World, album: &str, download: bool, location: bool) -> (String, String) {
    let (status, link) = send(
        &world.router,
        "POST",
        &format!("/api/v1/albums/{album}/share-links"),
        &world.anna,
        Some(json!({ "expires_in_days": 7, "allow_download": download, "show_location": location })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    (
        link["id"].as_str().unwrap().to_owned(),
        link["token"].as_str().unwrap().to_owned(),
    )
}

async fn catalog_db(world: &World) -> sqlx::SqlitePool {
    let path = world.data.path().join("db").join(imgstow_catalog::CATALOG_FILE);
    sqlx::SqlitePool::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_share_link_shows_its_album_and_nothing_else() {
    let world = world().await;
    let album = world.ids["album_id"].clone();
    let shared = world.ids["asset_id"].clone();
    let library: LibraryId = world.ids["library_id"].parse().unwrap();
    let other = world
        .app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|a| a.id.to_string())
        .find(|id| *id != shared)
        .unwrap();
    let (status, _) = send(
        &world.router,
        "POST",
        &format!("/api/v1/albums/{album}/items"),
        &world.anna,
        Some(json!({ "add": [shared] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (link_id, token) = make_link(&world, &album, false, false).await;
    assert_eq!(token.len(), 64);

    // Nothing without opening the link; a wrong token opens nothing.
    let (status, _) = visit(&world.router, "GET", "/api/v1/shared/album", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, cookie, _) = open_link(&world.router, &"0".repeat(64)).await;
    assert_eq!((status, cookie), (StatusCode::NOT_FOUND, None));

    let (status, cookie, set_cookie) = open_link(&world.router, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(set_cookie.contains("Path=/api/v1/shared"), "{set_cookie}");
    assert!(
        set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Strict"),
        "{set_cookie}"
    );
    let share = cookie.unwrap();
    let share = Some(share.as_str());

    let (_, info) = visit(&world.router, "GET", "/api/v1/shared/album", share, None).await;
    assert_eq!(info["name"], "Holidays");
    assert_eq!(info["count"], 1);
    let (_, page) = visit(&world.router, "GET", "/api/v1/shared/items", share, None).await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], shared.as_str());
    assert!(items[0].get("file_name").is_none(), "{page}");
    assert!(items[0]["gps_latitude"].is_null(), "{page}");

    let picture = |asset: &str, kind: &str| format!("/api/v1/shared/assets/{asset}/{kind}");
    let (status, _) = visit(&world.router, "GET", &picture(&shared, "thumbnail"), share, None).await;
    assert_eq!(status, StatusCode::OK);
    for kind in ["thumbnail", "preview", "video-preview"] {
        let (status, _) = visit(&world.router, "GET", &picture(&other, kind), share, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind} of a medium outside the album");
    }
    let (status, _) = visit(&world.router, "GET", &picture(&shared, "download"), share, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "this link does not allow saving");

    // The share cookie opens nothing else, and a session is no share.
    let (status, _) = visit(&world.router, "GET", "/api/v1/libraries", share, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = visit(
        &world.router,
        "GET",
        &format!("/api/v1/assets/{shared}/thumbnail"),
        share,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send(&world.router, "GET", "/api/v1/shared/album", &world.anna, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A medium in the trash is gone from the link.
    let (status, _) = send(
        &world.router,
        "POST",
        &format!("/api/v1/libraries/{library}/trash"),
        &world.anna,
        Some(json!({ "ids": [shared] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = visit(&world.router, "GET", &picture(&shared, "thumbnail"), share, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, page) = visit(&world.router, "GET", "/api/v1/shared/items", share, None).await;
    assert!(page["items"].as_array().unwrap().is_empty());

    // Revoked: the next request is refused, and the token opens nothing.
    let (status, revoked) = send(
        &world.router,
        "DELETE",
        &format!("/api/v1/share-links/{link_id}"),
        &world.anna,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(revoked["revoked_at"].is_string());
    assert!(revoked.get("token").is_none() && revoked.get("token_hash").is_none());
    let (status, _) = visit(&world.router, "GET", "/api/v1/shared/album", share, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = open_link(&world.router, &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn share_links_end_expire_and_show_only_what_they_allow() {
    let world = world().await;
    let album = world.ids["album_id"].clone();
    let asset = world.ids["asset_id"].clone();
    send(
        &world.router,
        "POST",
        &format!("/api/v1/albums/{album}/items"),
        &world.anna,
        Some(json!({ "add": [asset] })),
    )
    .await;
    let db = catalog_db(&world).await;
    sqlx::query("UPDATE assets SET gps_latitude = 47.37, gps_longitude = 8.54 WHERE id = ?1")
        .bind(&asset)
        .execute(&db)
        .await
        .unwrap();

    // Downloads and locations only when the link allows them.
    let (_, token) = make_link(&world, &album, true, true).await;
    let (_, cookie, _) = open_link(&world.router, &token).await;
    let share = cookie.unwrap();
    let (_, page) = visit(&world.router, "GET", "/api/v1/shared/items", Some(&share), None).await;
    assert_eq!(page["items"][0]["gps_latitude"], 47.37);
    let (status, _) = visit(
        &world.router,
        "GET",
        &format!("/api/v1/shared/assets/{asset}/download"),
        Some(&share),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, token) = make_link(&world, &album, false, false).await;
    let (_, cookie, _) = open_link(&world.router, &token).await;
    let (_, page) = visit(&world.router, "GET", "/api/v1/shared/items", cookie.as_deref(), None).await;
    assert!(page["items"][0]["gps_latitude"].is_null(), "{page}");

    // An expired link opens nothing, also for a visitor who opened it before.
    let (link_id, token) = make_link(&world, &album, false, false).await;
    let (_, cookie, _) = open_link(&world.router, &token).await;
    sqlx::query("UPDATE share_links SET expires_at = '2000-01-01T00:00:00Z' WHERE id = ?1")
        .bind(&link_id)
        .execute(&db)
        .await
        .unwrap();
    let (status, _) = visit(&world.router, "GET", "/api/v1/shared/album", cookie.as_deref(), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = open_link(&world.router, &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Invalid choices, folders and roles without the share right are refused.
    let (status, _) = send(
        &world.router,
        "POST",
        &format!("/api/v1/albums/{album}/share-links"),
        &world.anna,
        Some(json!({ "expires_in_days": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let library: LibraryId = world.ids["library_id"].parse().unwrap();
    let folder = world
        .app
        .create_album(library, None, AlbumKind::Folder, "Years")
        .await
        .unwrap();
    let (status, _) = send(
        &world.router,
        "POST",
        &format!("/api/v1/albums/{}/share-links", folder.id),
        &world.anna,
        Some(json!({ "expires_in_days": 7 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Guessing tokens is slowed down per address.
    let mut last = StatusCode::OK;
    for _ in 0..25 {
        last = open_link(&world.router, &"f".repeat(64)).await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
