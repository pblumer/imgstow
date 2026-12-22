//! Tenants of the cloud profile (IAM-01.6, DEP-04, ADR 0064): two tenants on
//! one host, each with its own PostgreSQL database and role. Everything of
//! one stays out of reach of the other: every protected route with the ids
//! of the other tenant, sessions, setup tokens, share links, events and
//! files. A disabled tenant is not served and keeps its data.
//!
//! Needs a PostgreSQL server (`IMGSTOW_TEST_POSTGRES`, see
//! `scripts/with-postgres.sh`); skipped without one.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use imgstow_api::security::REQUEST_HEADER;
use imgstow_catalog::operator::{Operator, TenantStatus};
use imgstow_server::cloud::{Cloud, CloudOptions, create_tenant, tenant_dir};
use imgstow_server::{EndpointPolicy, Limits};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const PASSWORD: &str = "a long tenant password";

/// A tenant as seen from outside: its host, its setup token and, once set
/// up, the session of its administrator.
struct Tenant {
    slug: String,
    host: String,
    setup: String,
    cookie: String,
}

struct Reply {
    status: StatusCode,
    cookie: Option<String>,
    body: Value,
    text: String,
}

async fn send(router: &Router, host: &str, method: &str, uri: &str, cookie: &str, body: Option<Value>) -> Reply {
    let builder = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header(header::HOST, host)
        .header(header::ORIGIN, format!("https://{host}"))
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
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Reply {
        status,
        cookie,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text,
    }
}

/// A unique short name: roles are global on a PostgreSQL server, and the
/// test server outlives one run.
fn slug(name: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{name}-{:x}", nanos % 0xffff_ffff_ffff)
}

struct Fixture {
    cloud: Cloud,
    router: Router,
    operator: Operator,
    data: tempfile::TempDir,
}

/// A cloud host with a new operator database, or `None` without a test server.
async fn fixture() -> Option<Fixture> {
    // An operator role that may create databases and roles, not a superuser.
    let url = imgstow_catalog::operator::testing::operator_url().await?;
    let url = imgstow_application::s3::Secret::new(url);
    let data = tempfile::tempdir().unwrap();
    let operator = Operator::connect(url.expose()).await.unwrap();
    let cloud = Cloud::new(
        CloudOptions {
            data_dir: data.path().to_path_buf(),
            bind: ([127, 0, 0, 1], 0).into(),
            trusted_proxies: Vec::new(),
            tools_dir: None,
            limits: Limits::default(),
            s3_endpoints: EndpointPolicy {
                allow_private: false,
                allow_http: false,
            },
            tls_ask: None,
            request_limit: Some(imgstow_server::RequestLimit::DEFAULT),
        },
        &url,
        ([127, 0, 0, 1], 8787).into(),
    )
    .await
    .unwrap();
    let router = cloud.router();
    Some(Fixture {
        cloud,
        router,
        operator,
        data,
    })
}

impl Fixture {
    async fn tenant(&self, name: &str) -> Tenant {
        let slug = slug(name);
        let host = format!("{slug}.photos.test");
        let created = create_tenant(self.data.path(), &self.operator, &slug, &host)
            .await
            .unwrap();
        assert_eq!(created.tenant.host, host);
        let setup = created.setup_url.split("#setup=").nth(1).unwrap().to_owned();
        self.cloud.refresh().await.unwrap();
        Tenant {
            slug,
            host,
            setup,
            cookie: String::new(),
        }
    }

    async fn set_up(&self, tenant: &mut Tenant, username: &str) {
        let reply = send(
            &self.router,
            &tenant.host,
            "POST",
            "/api/v1/setup",
            "",
            Some(json!({
                "setup_token": tenant.setup,
                "username": username,
                "display_name": username,
                "password": PASSWORD,
            })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text);
        let reply = send(
            &self.router,
            &tenant.host,
            "POST",
            "/api/v1/session",
            "",
            Some(json!({ "username": username, "password": PASSWORD })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.text);
        tenant.cookie = reply.cookie.unwrap();
    }

    async fn call(&self, tenant: &Tenant, method: &str, uri: &str, body: Option<Value>) -> Reply {
        send(&self.router, &tenant.host, method, uri, &tenant.cookie, body).await
    }
}

/// Fills tenant A: a library with media from its own folder, an album with
/// a share link. Returns the ids every protected path may name.
async fn fill(f: &Fixture, anna: &Tenant) -> (HashMap<&'static str, String>, String) {
    let media = tenant_dir(f.data.path(), &anna.slug).join("media/2024");
    std::fs::create_dir_all(&media).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for name in ["exif-full-rot6.jpg", "no-exif.png"] {
        std::fs::copy(fixtures.join(name), media.join(name)).unwrap();
    }
    let library = f
        .call(
            anna,
            "POST",
            "/api/v1/libraries",
            Some(json!({ "name": "Anna secret library" })),
        )
        .await;
    assert_eq!(library.status, StatusCode::CREATED, "{}", library.text);
    let library_id = library.body["id"].as_str().unwrap().to_owned();
    let folder = f
        .call(
            anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/folders"),
            Some(json!({ "path": media })),
        )
        .await;
    assert!(folder.status.is_success(), "{}", folder.text);
    let folder_id = folder.body["id"].as_str().unwrap().to_owned();
    let job = f
        .call(anna, "POST", &format!("/api/v1/folders/{folder_id}/scans"), None)
        .await;
    assert!(job.status.is_success(), "{}", job.text);
    let job_id = job.body["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let job = f.call(anna, "GET", &format!("/api/v1/jobs/{job_id}"), None).await;
        if job.body["status"] != "running" && job.body["status"] != "queued" {
            break;
        }
        assert!(Instant::now() < deadline, "the scan did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let assets = f
        .call(anna, "GET", &format!("/api/v1/libraries/{library_id}/assets"), None)
        .await;
    assert_eq!(assets.body["total"], 2, "{}", assets.text);
    let asset_id = assets.body["items"][0]["id"].as_str().unwrap().to_owned();
    let album = f
        .call(
            anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/albums"),
            Some(json!({ "name": "Anna secret album", "kind": "album" })),
        )
        .await;
    let album_id = album.body["id"].as_str().unwrap().to_owned();
    let added = f
        .call(
            anna,
            "POST",
            &format!("/api/v1/albums/{album_id}/items"),
            Some(json!({ "add": [asset_id] })),
        )
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    let link = f
        .call(
            anna,
            "POST",
            &format!("/api/v1/albums/{album_id}/share-links"),
            Some(json!({ "expires_in_days": 7, "allow_download": true, "show_location": true })),
        )
        .await;
    assert_eq!(link.status, StatusCode::CREATED, "{}", link.text);
    let account = f.call(anna, "GET", "/api/v1/account", None).await;
    let sessions = f.call(anna, "GET", "/api/v1/account/sessions", None).await;
    let mut ids = HashMap::new();
    ids.insert("library_id", library_id);
    ids.insert("folder_id", folder_id);
    ids.insert("job_id", job_id);
    ids.insert("asset_id", asset_id);
    ids.insert("album_id", album_id);
    ids.insert("share_link_id", link.body["id"].as_str().unwrap().to_owned());
    if let Some(user) = account.body["id"].as_str() {
        ids.insert("user_id", user.to_owned());
    }
    if let Some(session) = sessions.body[0]["id"].as_str() {
        ids.insert("session_id", session.to_owned());
    }
    (ids, link.body["token"].as_str().unwrap().to_owned())
}

/// IAM-01.6: Ben's tenant reaches nothing of Anna's tenant, through any
/// protected route, session, setup token, share link, event stream or file.
#[tokio::test]
async fn tenants_reach_nothing_of_each_other() {
    let Some(f) = fixture().await else {
        return;
    };
    let mut anna = f.tenant("anna").await;
    let mut ben = f.tenant("ben").await;

    // A setup token opens only its own tenant.
    let reply = send(
        &f.router,
        &ben.host,
        "POST",
        "/api/v1/setup",
        "",
        Some(json!({ "setup_token": anna.setup, "username": "mallory", "display_name": "M", "password": PASSWORD })),
    )
    .await;
    assert!(reply.status.is_client_error(), "{} {}", reply.status, reply.text);
    f.set_up(&mut anna, "anna").await;
    f.set_up(&mut ben, "ben").await;
    let (ids, token) = fill(&f, &anna).await;

    // Anna's session means nothing at Ben's host.
    let reply = send(&f.router, &ben.host, "GET", "/api/v1/account", &anna.cookie, None).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{}", reply.text);
    let reply = send(&f.router, &anna.host, "GET", "/api/v1/account", &anna.cookie, None).await;
    assert_eq!(reply.status, StatusCode::OK);

    // Every protected route, with Anna's ids, as Ben's administrator at Ben's host.
    let secrets: Vec<&str> = ids
        .values()
        .map(String::as_str)
        .chain(["Anna secret library", "Anna secret album", "exif-full-rot6", "anna"])
        .collect();
    let mut checked = 0;
    for (method, path, _) in imgstow_api::authz::RULES {
        let mut uri = format!("/api/v1{path}");
        for (name, value) in &ids {
            uri = uri.replace(&format!("{{{name}}}"), value);
        }
        // Ids Anna's tenant has none of: any id is someone else's.
        let other = "01a2b3c4-0000-7000-8000-000000000000".to_owned();
        for name in [
            "export_id",
            "import_id",
            "preset_id",
            "smart_album_id",
            "transfer_id",
            "upload_id",
            "variant_id",
            "name",
            "m",
            "p",
        ] {
            uri = uri.replace(&format!("{{{name}}}"), &other);
        }
        assert!(!uri.contains('{'), "no id for {uri}");
        let has_ids = path.contains('{');
        if !has_ids && *method != "GET" {
            // Ben's own settings and account: nothing of Anna's to reach.
            continue;
        }
        let body = (*method != "GET" && *method != "DELETE").then(|| json!({}));
        let reply = f.call(&ben, method, &uri, body).await;
        if has_ids {
            assert!(
                reply.status.is_client_error(),
                "{method} {uri} at Ben's host: {} {}",
                reply.status,
                reply.text
            );
        }
        // An error may repeat the id Ben sent; nothing else of Anna's.
        for secret in secrets.iter().filter(|s| !uri.contains(*s)) {
            assert!(
                !reply.text.contains(secret),
                "{method} {uri} at Ben's host names {secret:?}: {}",
                reply.text
            );
        }
        checked += 1;
    }
    assert!(checked > 100, "{checked} routes");

    // Anna's share link opens nothing at Ben's host, and still works at hers.
    let reply = send(
        &f.router,
        &ben.host,
        "POST",
        "/api/v1/shared/session",
        "",
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.text);
    let reply = send(
        &f.router,
        &anna.host,
        "POST",
        "/api/v1/shared/session",
        "",
        Some(json!({ "token": token })),
    )
    .await;
    assert!(reply.status.is_success(), "{}", reply.text);

    // Ben's own library is his alone; Anna's is untouched.
    let libraries = f.call(&ben, "GET", "/api/v1/libraries", None).await;
    assert_eq!(libraries.body, json!([]), "{}", libraries.text);
    let assets = f
        .call(
            &anna,
            "GET",
            &format!("/api/v1/libraries/{}/assets", ids["library_id"]),
            None,
        )
        .await;
    assert_eq!(assets.body["total"], 2, "{}", assets.text);

    // Ben's tenant cannot name a folder of Anna's tenant.
    let ben_library = f
        .call(&ben, "POST", "/api/v1/libraries", Some(json!({ "name": "Ben" })))
        .await;
    let anna_media = tenant_dir(f.data.path(), &anna.slug).join("media/2024");
    let reply = f
        .call(
            &ben,
            "POST",
            &format!("/api/v1/libraries/{}/folders", ben_library.body["id"].as_str().unwrap()),
            Some(json!({ "path": anna_media })),
        )
        .await;
    assert!(reply.status.is_client_error(), "{} {}", reply.status, reply.text);

    // Below imgstow as well: Ben's role may not even connect to Anna's database.
    let anna_record = f.operator.find(&anna.slug).await.unwrap();
    let mut crossed = f.operator.find(&ben.slug).await.unwrap();
    let ben_password = std::fs::read_to_string(tenant_dir(f.data.path(), &ben.slug).join("database-password")).unwrap();
    crossed.database = anna_record.database.clone();
    // A bare connection: nothing after it (such as migrations) may be what
    // is refused.
    let refused = sqlx::ConnectOptions::connect(
        &f.operator
            .tenant_options(&crossed, &imgstow_application::s3::Secret::new(ben_password)),
    )
    .await;
    let Err(err): Result<sqlx::PgConnection, _> = refused else {
        panic!("Ben's role connected to Anna's database")
    };
    assert!(err.to_string().contains("permission denied for database"), "{err}");

    // Hosts without a tenant: the same answer, whatever the reason.
    for host in [
        "nobody.photos.test",
        "127.0.0.1:8787",
        &format!("{}.photos.test:1", anna.slug),
    ] {
        let reply = send(&f.router, host, "GET", "/api/v1/system", &anna.cookie, None).await;
        assert_eq!(reply.status, StatusCode::MISDIRECTED_REQUEST, "{host}");
    }
    f.cloud.close().await;
}

/// A disabled tenant is not served, without saying so, and keeps its data:
/// enabled again, its administrator signs in as before.
#[tokio::test]
async fn a_disabled_tenant_is_not_served_and_keeps_its_data() {
    let Some(f) = fixture().await else {
        return;
    };
    let mut anna = f.tenant("anna").await;
    f.set_up(&mut anna, "anna").await;
    let created = f
        .call(&anna, "POST", "/api/v1/libraries", Some(json!({ "name": "Family" })))
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    // The setup token is spent: the file goes when the tenant opens again.
    let dir = tenant_dir(f.data.path(), &anna.slug);
    assert!(dir.join("setup-token").exists());

    // The proxy may get a certificate for an active tenant's host only (ADR 0067).
    let ask = |domain: String| {
        let router = f.cloud.tls_ask_router();
        async move {
            let request = Request::builder()
                .uri(format!("/tls-ask?domain={domain}"))
                .body(Body::empty())
                .unwrap();
            router.oneshot(request).await.unwrap().status()
        }
    };
    let name = anna.host.split(':').next().unwrap().to_owned();
    assert_eq!(ask(name.clone()).await, StatusCode::OK);
    assert_eq!(ask(name.to_uppercase()).await, StatusCode::OK);
    assert_eq!(ask(format!("x{name}")).await, StatusCode::NOT_FOUND);
    assert_eq!(ask("example.org".into()).await, StatusCode::NOT_FOUND);

    f.operator.set_status(&anna.slug, TenantStatus::Disabled).await.unwrap();
    f.cloud.refresh().await.unwrap();
    assert_eq!(ask(name.clone()).await, StatusCode::NOT_FOUND);
    let reply = f.call(&anna, "GET", "/api/v1/account", None).await;
    assert_eq!(reply.status, StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(reply.text, "no imgstow at this address\n");

    f.operator.set_status(&anna.slug, TenantStatus::Active).await.unwrap();
    f.cloud.refresh().await.unwrap();
    // Sessions live in the tenant's database: the old one still holds.
    let libraries = f.call(&anna, "GET", "/api/v1/libraries", None).await;
    assert_eq!(libraries.status, StatusCode::OK, "{}", libraries.text);
    assert_eq!(libraries.body[0]["name"], "Family");
    assert!(!dir.join("setup-token").exists(), "spent setup token removed");
    let reply = send(
        &f.router,
        &anna.host,
        "POST",
        "/api/v1/setup",
        "",
        Some(json!({ "setup_token": anna.setup, "username": "again", "display_name": "A", "password": PASSWORD })),
    )
    .await;
    assert!(reply.status.is_client_error(), "{}", reply.text);
    f.cloud.close().await;
}

/// The operator registry refuses a second tenant with the same name or host,
/// and makes nothing for an invalid one.
#[tokio::test]
async fn tenant_names_and_hosts_are_unique() {
    let Some(f) = fixture().await else {
        return;
    };
    let anna = f.tenant("anna").await;
    let again = create_tenant(f.data.path(), &f.operator, &anna.slug, "other.photos.test").await;
    assert!(again.is_err());
    let other = slug("other");
    let same_host = create_tenant(f.data.path(), &f.operator, &other, &anna.host).await;
    assert!(same_host.err().unwrap().to_string().contains("exists already"));
    assert!(
        !tenant_dir(f.data.path(), &other).exists(),
        "nothing is left of a refused tenant"
    );
    for bad in ["A", "x", "has space"] {
        assert!(
            create_tenant(f.data.path(), &f.operator, bad, "x.photos.test")
                .await
                .is_err()
        );
    }
    let tenants = f.operator.list().await.unwrap();
    assert_eq!(tenants.len(), 1);
    assert_eq!(tenants[0].status, TenantStatus::Active);
    f.cloud.close().await;
}

/// Waits for a job to end and returns its status.
async fn finish(f: &Fixture, tenant: &Tenant, job: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let reply = f.call(tenant, "GET", &format!("/api/v1/jobs/{job}"), None).await;
        let status = reply.body["status"].as_str().unwrap_or("").to_owned();
        if status != "running" && status != "queued" {
            return status;
        }
        assert!(Instant::now() < deadline, "job {job} did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// ADR 0065 (STO, DEP-04): each tenant's libraries get managed storage below
/// the tenant's own prefix of the provided bucket, reached with a key of its
/// own that reaches nothing else; a tenant's own buckets follow the cloud
/// endpoint policy.
#[tokio::test]
async fn provided_storage_keeps_each_tenant_in_its_prefix() {
    use imgstow_application::s3::{ProvidedStorage, Secret};
    use imgstow_storage_s3::testing::TestServer;
    let Some(f) = fixture().await else {
        return;
    };
    let mut anna = f.tenant("anna").await;
    let mut ben = f.tenant("ben").await;
    let without = f.tenant("carla").await;
    let s3 = TestServer::start_with_keys(&[
        ("anna-key", "anna-secret-0123456789", "tenants/anna/"),
        ("ben-key", "ben-secret-0123456789", "tenants/ben/"),
    ])
    .await;
    s3.create_bucket("provided").await;
    for (tenant, key, prefix) in [(&anna, "anna", "tenants/anna"), (&ben, "ben", "tenants/ben")] {
        imgstow_server::cloud::set_provided_storage(
            f.data.path(),
            &tenant.slug,
            &ProvidedStorage {
                endpoint: Some(s3.endpoint()),
                region: String::new(),
                bucket: "provided".into(),
                prefix: prefix.into(),
                path_style: Some(true),
                access_key_id: format!("{key}-key"),
                secret_access_key: Secret::new(format!("{key}-secret-0123456789")),
            },
        )
        .unwrap();
    }
    let file = tenant_dir(f.data.path(), &anna.slug).join("provided-storage.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    f.set_up(&mut anna, "anna").await;
    f.set_up(&mut ben, "ben").await;
    let system = f.call(&anna, "GET", "/api/v1/system", None).await;
    assert_eq!(system.body["provided_storage"], true, "{}", system.text);
    assert!(!system.text.contains("anna-secret"), "the key is never shown");

    // Anna's library gets its prefix below hers, once.
    let library = f
        .call(&anna, "POST", "/api/v1/libraries", Some(json!({ "name": "Family" })))
        .await;
    let library_id = library.body["id"].as_str().unwrap().to_owned();
    let root = f
        .call(
            &anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/provided-storage"),
            Some(json!({ "display_name": "Our photos" })),
        )
        .await;
    assert_eq!(root.status, StatusCode::CREATED, "{}", root.text);
    assert_eq!(root.body["connection"]["prefix"], format!("tenants/anna/{library_id}/"));
    assert_eq!(root.body["access_mode"], "read_write");
    assert!(!root.text.contains("anna-secret"));
    let again = f
        .call(
            &anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/provided-storage"),
            Some(json!({})),
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);

    // An import copies into it.
    let source = tenant_dir(f.data.path(), &anna.slug).join("media/card");
    std::fs::create_dir_all(&source).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for name in ["exif-full-rot6.jpg", "no-exif.png"] {
        std::fs::copy(fixtures.join(name), source.join(name)).unwrap();
    }
    let import = f
        .call(
            &anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/imports"),
            Some(json!({ "source": source, "target_root_id": root.body["id"], "layout": "flat" })),
        )
        .await;
    assert!(import.status.is_success(), "{}", import.text);
    let plan = import.body["plan_job_id"].as_str().unwrap().to_owned();
    assert_eq!(finish(&f, &anna, &plan).await, "succeeded");
    let started = f
        .call(
            &anna,
            "POST",
            &format!("/api/v1/imports/{}/start", import.body["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert!(started.status.is_success(), "{}", started.text);
    let copy = started.body["copy_job_id"].as_str().unwrap().to_owned();
    assert_eq!(finish(&f, &anna, &copy).await, "succeeded");
    let assets = f
        .call(&anna, "GET", &format!("/api/v1/libraries/{library_id}/assets"), None)
        .await;
    assert_eq!(assets.body["total"], 2, "{}", assets.text);

    // Anna's key reaches nothing of Ben's prefix, not even to list it.
    let ben_library = f
        .call(&ben, "POST", "/api/v1/libraries", Some(json!({ "name": "Ben" })))
        .await;
    let ben_library_id = ben_library.body["id"].as_str().unwrap().to_owned();
    let ben_root = f
        .call(
            &ben,
            "POST",
            &format!("/api/v1/libraries/{ben_library_id}/provided-storage"),
            Some(json!({})),
        )
        .await;
    assert_eq!(ben_root.status, StatusCode::CREATED, "{}", ben_root.text);
    assert_eq!(
        ben_root.body["connection"]["prefix"],
        format!("tenants/ben/{ben_library_id}/")
    );
    let crossing = f
        .call(
            &anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/s3-roots"),
            Some(json!({
                "endpoint": s3.endpoint(),
                "bucket": "provided",
                "prefix": format!("tenants/ben/{ben_library_id}"),
                "path_style": true,
                "access_key_id": "anna-key",
                "secret_access_key": "anna-secret-0123456789",
            })),
        )
        .await;
    assert_eq!(crossing.status, StatusCode::FORBIDDEN, "{}", crossing.text);

    // Own buckets (BYOS): public HTTPS endpoints only.
    for endpoint in [
        "http://10.0.0.5:9000",
        "https://10.0.0.5",
        "http://s3.example.com",
        "http://127.0.0.2:9000",
    ] {
        let reply = f
            .call(
                &anna,
                "POST",
                &format!("/api/v1/libraries/{library_id}/s3-roots"),
                Some(json!({
                    "endpoint": endpoint,
                    "bucket": "mine",
                    "access_key_id": "own-key",
                    "secret_access_key": "own-secret-0123456789",
                })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{endpoint}: {}", reply.text);
    }

    // A tenant without provided storage is told so.
    let mut carla = without;
    f.set_up(&mut carla, "carla").await;
    let system = f.call(&carla, "GET", "/api/v1/system", None).await;
    assert_eq!(system.body["provided_storage"], false);
    let library = f
        .call(&carla, "POST", "/api/v1/libraries", Some(json!({ "name": "C" })))
        .await;
    let reply = f
        .call(
            &carla,
            "POST",
            &format!(
                "/api/v1/libraries/{}/provided-storage",
                library.body["id"].as_str().unwrap()
            ),
            Some(json!({})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", reply.text);
    f.cloud.close().await;
}

/// Plans and runs an import of `source` into `root`; returns the copy job's
/// end status, the job and the import's items.
async fn import_into(
    f: &Fixture,
    tenant: &Tenant,
    library: &str,
    root: &Value,
    source: &Path,
) -> (String, Value, String) {
    let import = f
        .call(
            tenant,
            "POST",
            &format!("/api/v1/libraries/{library}/imports"),
            Some(json!({ "source": source, "target_root_id": root["id"], "layout": "flat" })),
        )
        .await;
    assert!(import.status.is_success(), "{}", import.text);
    let plan = import.body["plan_job_id"].as_str().unwrap().to_owned();
    assert_eq!(finish(f, tenant, &plan).await, "succeeded");
    let started = f
        .call(
            tenant,
            "POST",
            &format!("/api/v1/imports/{}/start", import.body["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert!(started.status.is_success(), "{}", started.text);
    let copy = started.body["copy_job_id"].as_str().unwrap().to_owned();
    let status = finish(f, tenant, &copy).await;
    let job = f.call(tenant, "GET", &format!("/api/v1/jobs/{copy}"), None).await;
    let items = f
        .call(
            tenant,
            "GET",
            &format!("/api/v1/imports/{}/items", import.body["id"].as_str().unwrap()),
            None,
        )
        .await;
    (status, job.body, items.text)
}

/// ADR 0066: the bytes a tenant keeps in its provided storage are measured at
/// the provider and limited; so are its requests per day. The operator's
/// changes apply without reopening the tenant.
#[tokio::test]
async fn quotas_limit_the_provided_storage() {
    use imgstow_application::s3::{ProvidedStorage, Secret};
    use imgstow_storage_s3::testing::TestServer;
    let Some(f) = fixture().await else {
        return;
    };
    let mut anna = f.tenant("anna").await;
    let s3 = TestServer::start_with_keys(&[("anna-key", "anna-secret-0123456789", "tenants/anna/")]).await;
    s3.create_bucket("provided").await;
    // Something is there already: the measurement finds it.
    s3.put("provided", "tenants/anna/old/leftover.bin", &[0u8; 5000]).await;
    imgstow_server::cloud::set_provided_storage(
        f.data.path(),
        &anna.slug,
        &ProvidedStorage {
            endpoint: Some(s3.endpoint()),
            region: String::new(),
            bucket: "provided".into(),
            prefix: "tenants/anna".into(),
            path_style: Some(true),
            access_key_id: "anna-key".into(),
            secret_access_key: Secret::new("anna-secret-0123456789"),
        },
    )
    .unwrap();
    f.operator.set_quota(&anna.slug, Some(Some(5000)), None).await.unwrap();
    f.cloud.refresh().await.unwrap();
    f.set_up(&mut anna, "anna").await;
    let deadline = Instant::now() + Duration::from_secs(30);
    let quota = loop {
        let system = f.call(&anna, "GET", "/api/v1/system", None).await;
        if !system.body["provided_quota"]["stored_bytes"].is_null() {
            break system.body["provided_quota"].clone();
        }
        assert!(Instant::now() < deadline, "not measured: {}", system.text);
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(quota["stored_bytes"], 5000);
    assert_eq!(quota["storage_bytes_limit"], 5000);
    assert!(quota["requests_per_day_limit"].is_null());

    let library = f
        .call(&anna, "POST", "/api/v1/libraries", Some(json!({ "name": "Family" })))
        .await;
    let library_id = library.body["id"].as_str().unwrap().to_owned();
    let root = f
        .call(
            &anna,
            "POST",
            &format!("/api/v1/libraries/{library_id}/provided-storage"),
            Some(json!({})),
        )
        .await;
    assert_eq!(root.status, StatusCode::CREATED, "{}", root.text);
    let source = tenant_dir(f.data.path(), &anna.slug).join("media/card");
    std::fs::create_dir_all(&source).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for name in ["exif-full-rot6.jpg", "no-exif.png"] {
        std::fs::copy(fixtures.join(name), source.join(name)).unwrap();
    }

    // Full: nothing is copied, and each medium says why.
    let (status, job, items) = import_into(&f, &anna, &library_id, &root.body, &source).await;
    assert_ne!(status, "succeeded", "{job}");
    assert_eq!(job["added"], 0, "{job}");
    assert_eq!(job["error_count"], 2, "{job}");
    assert!(items.contains("provided storage is full"), "{items}");
    let assets = f
        .call(&anna, "GET", &format!("/api/v1/libraries/{library_id}/assets"), None)
        .await;
    assert_eq!(assets.body["total"], 0, "{}", assets.text);

    // More room, given by the operator, applies at once.
    f.operator.set_quota(&anna.slug, Some(None), None).await.unwrap();
    f.cloud.refresh().await.unwrap();
    let (status, job, _) = import_into(&f, &anna, &library_id, &root.body, &source).await;
    assert_eq!(status, "succeeded", "{job}");
    let system = f.call(&anna, "GET", "/api/v1/system", None).await;
    let stored = system.body["provided_quota"]["stored_bytes"].as_u64().unwrap();
    assert!(stored > 5000, "uploads are added: {}", system.text);
    let requests = system.body["provided_quota"]["requests_today"].as_u64().unwrap();
    assert!(requests > 0, "{}", system.text);

    // Requests per day: once used up, the provided storage refuses more.
    f.operator
        .set_quota(&anna.slug, None, Some(Some(requests)))
        .await
        .unwrap();
    f.cloud.refresh().await.unwrap();
    let other = f
        .call(&anna, "POST", "/api/v1/libraries", Some(json!({ "name": "Other" })))
        .await;
    let refused = f
        .call(
            &anna,
            "POST",
            &format!(
                "/api/v1/libraries/{}/provided-storage",
                other.body["id"].as_str().unwrap()
            ),
            Some(json!({})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::INSUFFICIENT_STORAGE, "{}", refused.text);
    assert!(refused.text.contains("requests of today"), "{}", refused.text);
    f.cloud.close().await;
}

/// Separation at scale (M6 step 7): eight tenants work at the same time, each
/// with its own administrator and library. Each sees only its own library;
/// every session is refused at every other host, and every library id at
/// every other tenant.
#[tokio::test]
async fn many_tenants_at_once_see_only_their_own() {
    use futures_util::future::join_all;
    let Some(f) = fixture().await else {
        return;
    };
    const COUNT: usize = 8;
    let mut tenants = Vec::new();
    for i in 0..COUNT {
        let mut tenant = f.tenant(&format!("t{i}")).await;
        f.set_up(&mut tenant, &format!("admin{i}")).await;
        tenants.push(tenant);
    }

    // All at once: each makes its library and reads its list a few times.
    let libraries: Vec<String> = join_all(tenants.iter().map(|t| {
        let f = &f;
        async move {
            let created = f
                .call(
                    t,
                    "POST",
                    "/api/v1/libraries",
                    Some(json!({ "name": format!("Library of {}", t.slug) })),
                )
                .await;
            assert_eq!(created.status, StatusCode::CREATED, "{}", created.text);
            for _ in 0..5 {
                let list = f.call(t, "GET", "/api/v1/libraries", None).await;
                assert_eq!(list.status, StatusCode::OK, "{}", list.text);
                let names: Vec<&str> = list
                    .body
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| l["name"].as_str().unwrap())
                    .collect();
                assert_eq!(names, [format!("Library of {}", t.slug)], "{}", t.slug);
            }
            created.body["id"].as_str().unwrap().to_owned()
        }
    }))
    .await;

    // Every pair, also at the same time.
    let pairs: Vec<(usize, usize)> = (0..COUNT)
        .flat_map(|i| (0..COUNT).filter(move |&j| j != i).map(move |j| (i, j)))
        .collect();
    join_all(pairs.iter().map(|&(i, j)| {
        let (f, tenants, libraries) = (&f, &tenants, &libraries);
        async move {
            let (own, other) = (&tenants[i], &tenants[j]);
            let session = send(&f.router, &other.host, "GET", "/api/v1/libraries", &own.cookie, None).await;
            assert_eq!(
                session.status,
                StatusCode::UNAUTHORIZED,
                "{}'s session at {}",
                own.slug,
                other.slug
            );
            let reach = f
                .call(
                    other,
                    "GET",
                    &format!("/api/v1/libraries/{}/assets", libraries[i]),
                    None,
                )
                .await;
            assert!(
                reach.status.is_client_error(),
                "{}'s library at {}: {}",
                own.slug,
                other.slug,
                reach.status
            );
            assert!(!reach.text.contains(&format!("Library of {}", own.slug)));
        }
    }))
    .await;
    f.cloud.close().await;
}

/// A creation interrupted after the registry entry (a crash in `tenant
/// create`) leaves a tenant that is `creating`: it is never served, its name
/// is not taken over by accident, and `discard` removes database, role,
/// entry and folder so that the name can be used again. A served tenant
/// cannot be discarded.
#[tokio::test]
async fn an_interrupted_creation_is_never_served_and_can_be_discarded() {
    use imgstow_server::cloud::discard_tenant;
    let Some(f) = fixture().await else {
        return;
    };
    let slug = slug("half");
    let host = format!("{slug}.photos.test");
    // As far as a crash got: the entry, the database and role, a folder.
    let half = f.operator.create(&slug, &host).await.unwrap();
    assert_eq!(half.tenant.status, TenantStatus::Creating);
    std::fs::create_dir_all(tenant_dir(f.data.path(), &slug)).unwrap();
    f.cloud.refresh().await.unwrap();
    let reply = send(&f.router, &host, "GET", "/api/v1/health", "", None).await;
    assert_eq!(reply.status, StatusCode::MISDIRECTED_REQUEST);
    assert!(f.operator.set_status(&slug, TenantStatus::Active).await.is_err());
    let again = create_tenant(f.data.path(), &f.operator, &slug, &host).await;
    let message = format!("{:#}", again.err().unwrap());
    assert!(message.contains("tenant discard"), "{message}");

    discard_tenant(f.data.path(), &f.operator, &slug).await.unwrap();
    assert!(!tenant_dir(f.data.path(), &slug).exists());
    assert!(f.operator.find(&slug).await.is_err());
    let mut tenant = Tenant {
        setup: create_tenant(f.data.path(), &f.operator, &slug, &host)
            .await
            .unwrap()
            .setup_url
            .split("#setup=")
            .nth(1)
            .unwrap()
            .to_owned(),
        slug: slug.clone(),
        host: host.clone(),
        cookie: String::new(),
    };
    f.cloud.refresh().await.unwrap();
    f.set_up(&mut tenant, "admin").await;
    let refused = discard_tenant(f.data.path(), &f.operator, &slug).await;
    assert!(refused.is_err(), "a served tenant was discarded");
    assert!(tenant_dir(f.data.path(), &slug).join("database-password").exists());
    f.cloud.close().await;
}
