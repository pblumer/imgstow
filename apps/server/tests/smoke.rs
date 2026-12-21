//! Starts the real `imgstow-server` binary and runs the M0 slice over TCP:
//! the first administrator with the printed setup link, library, folder,
//! scan, timeline, thumbnail; then a restart signs in with the account.
//! Thumbnails need libvips; without it the test accepts 503 unless
//! `IMGSTOW_REQUIRE_MEDIA_TOOLS=1`.

use rustls::pki_types::pem::PemObject;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Server {
    child: Child,
    addr: SocketAddr,
    /// The one-time setup token, while the server has no account.
    setup: Option<String>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(data: &Path, media: &Path) -> Server {
    start_with(data, media, &[])
}

fn start_with(data: &Path, media: &Path, extra: &[&std::ffi::OsStr]) -> Server {
    start_on(None, data, media, extra)
}

/// Starts the server, with its catalog in the PostgreSQL database of
/// `database` instead of the data directory.
fn start_on(database: Option<&str>, data: &Path, media: &Path, extra: &[&std::ffi::OsStr]) -> Server {
    let mut command = Command::new(env!("CARGO_BIN_EXE_imgstow-server"));
    match database {
        Some(url) => command.env("IMGSTOW_DATABASE_URL", url),
        None => command.env_remove("IMGSTOW_DATABASE_URL"),
    };
    let mut child = command
        .args(["--bind", "127.0.0.1:0", "--data-dir"])
        .arg(data)
        .arg("--media-root")
        .arg(media)
        .args(extra)
        .env_remove("IMGSTOW_BACKUP_ROOT")
        .env_remove("IMGSTOW_ACCESS_KEY")
        .env_remove("IMGSTOW_SETUP_TOKEN")
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("server starts");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut url = None;
    for line in lines.by_ref() {
        let line = line.unwrap();
        if line.contains("/#setup=") || line.starts_with("Sign in at ") {
            url = Some(line.trim_start_matches("Sign in at ").to_owned());
            break;
        }
    }
    let url = url.expect("server prints a setup or sign-in link");
    let rest = url.strip_prefix("http://").unwrap();
    let (addr, fragment) = rest.split_once('/').unwrap();
    Server {
        child,
        addr: addr.parse().unwrap(),
        setup: fragment.strip_prefix("#setup=").map(str::to_owned),
    }
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// Minimal HTTP/1.1 client (one request per connection).
fn http(server: &Server, method: &str, path: &str, cookie: Option<&str>, body: Option<Value>) -> Reply {
    try_http(server.addr, method, path, cookie, body).expect("the server answers")
}

/// Like `http`, but `None` when the server cannot be reached or stops
/// answering (crash tests).
fn try_http(addr: SocketAddr, method: &str, path: &str, cookie: Option<&str>, body: Option<Value>) -> Option<Reply> {
    let mut stream = TcpStream::connect(addr).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(30))).ok()?;
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nX-Imgstow-Request: 1\r\nConnection: close\r\n"
    );
    if let Some(cookie) = cookie {
        request.push_str(&format!("Cookie: {cookie}\r\n"));
    }
    if !body.is_empty() {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    request.push_str("\r\n");
    request.push_str(&body);
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;

    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8(raw[..split].to_vec()).ok()?;
    let mut body = raw[split + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let chunked = headers
        .iter()
        .any(|(n, v)| n.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked"));
    if chunked {
        body = dechunk(&body);
    }
    Some(Reply { status, headers, body })
}

/// Decodes a chunked body; a body cut off by a crash yields what arrived.
fn dechunk(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(line_end) = data.windows(2).position(|w| w == b"\r\n") {
        let Some(size) = std::str::from_utf8(&data[..line_end])
            .ok()
            .and_then(|s| usize::from_str_radix(s.trim(), 16).ok())
        else {
            break;
        };
        data = &data[line_end + 2..];
        if size == 0 || data.len() < size {
            break;
        }
        out.extend_from_slice(&data[..size]);
        data = data.get(size + 2..).unwrap_or_default();
    }
    out
}

#[test]
fn headless_server_runs_the_media_slice() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media/exif-full-rot6.jpg");
    std::fs::copy(&fixture, media.path().join("photo.jpg")).unwrap();
    let original = std::fs::read(media.path().join("photo.jpg")).unwrap();

    let server = start(data.path(), media.path());

    let reply = http(&server, "GET", "/api/v1/health", None, None);
    assert_eq!(reply.status, 200);
    assert_eq!(http(&server, "GET", "/api/v1/libraries", None, None).status, 401);

    let setup = server.setup.clone().expect("a new server prints a setup link");
    let wrong = http(
        &server,
        "POST",
        "/api/v1/setup",
        None,
        Some(
            json!({ "setup_token": "0".repeat(64), "username": "anna", "display_name": "Anna", "password": "a long password" }),
        ),
    );
    assert_eq!(wrong.status, 401);
    let reply = http(
        &server,
        "POST",
        "/api/v1/setup",
        None,
        Some(
            json!({ "setup_token": setup, "username": "anna", "display_name": "Anna", "password": "a long password" }),
        ),
    );
    assert_eq!(reply.status, 201, "{}", String::from_utf8_lossy(&reply.body));
    assert_eq!(reply.json()["is_admin"], true);
    let again = http(
        &server,
        "POST",
        "/api/v1/setup",
        None,
        Some(json!({ "setup_token": setup, "username": "eve", "display_name": "Eve", "password": "a long password" })),
    );
    assert_eq!(again.status, 409, "the setup works once");
    let cookie = reply
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let cookie = Some(cookie.as_str());

    let system = http(&server, "GET", "/api/v1/system", cookie, None).json();
    assert_eq!(system["folder_policy"], "allow_list");

    let library = http(
        &server,
        "POST",
        "/api/v1/libraries",
        cookie,
        Some(json!({ "name": "Smoke" })),
    )
    .json();
    let library_id = library["id"].as_str().unwrap();

    let outside = tempfile::tempdir().unwrap();
    let reply = http(
        &server,
        "POST",
        &format!("/api/v1/libraries/{library_id}/folders"),
        cookie,
        Some(json!({ "path": outside.path() })),
    );
    assert_eq!(reply.status, 403, "folders outside --media-root are refused");

    let reply = http(
        &server,
        "POST",
        &format!("/api/v1/libraries/{library_id}/folders"),
        cookie,
        Some(json!({ "path": media.path() })),
    );
    assert_eq!(reply.status, 201);
    let folder_id = reply.json()["id"].as_str().unwrap().to_owned();

    let job = http(
        &server,
        "POST",
        &format!("/api/v1/folders/{folder_id}/scans"),
        cookie,
        None,
    )
    .json();
    let job_id = job["id"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let job = loop {
        let job = http(&server, "GET", &format!("/api/v1/jobs/{job_id}"), cookie, None).json();
        if job["status"] != "running" {
            break job;
        }
        assert!(Instant::now() < deadline, "scan did not finish");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(job["status"], "succeeded", "{job}");

    let page = http(
        &server,
        "GET",
        &format!("/api/v1/libraries/{library_id}/assets"),
        cookie,
        None,
    )
    .json();
    assert_eq!(page["total"], 1);
    let asset = &page["items"][0];
    let asset_id = asset["id"].as_str().unwrap();

    let reply = http(
        &server,
        "GET",
        &format!("/api/v1/assets/{asset_id}/thumbnail"),
        cookie,
        None,
    );
    let require_tools = std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").is_ok_and(|v| v == "1");
    if reply.status == 503 && !require_tools {
        eprintln!(
            "skipping thumbnail check: media tools missing ({})",
            String::from_utf8_lossy(&reply.body)
        );
    } else {
        assert_eq!(reply.status, 200, "{}", String::from_utf8_lossy(&reply.body));
        assert_eq!(reply.header("content-type"), Some("image/jpeg"));
        assert_eq!(&reply.body[..2], b"\xff\xd8", "a JPEG");
        // Orientation 6 on a 64x48 sensor image: displayed portrait.
        assert_eq!(asset["width"], 48);
        assert_eq!(asset["height"], 64);
    }

    assert_eq!(
        std::fs::read(media.path().join("photo.jpg")).unwrap(),
        original,
        "original unchanged"
    );
    assert!(data.path().join("catalog.sqlite3").exists());

    // After a restart there is no setup link; the account signs in.
    drop(server);
    let server = start(data.path(), media.path());
    assert!(server.setup.is_none());
    let state = http(&server, "GET", "/api/v1/session", None, None).json();
    assert_eq!(state["method"], "accounts");
    assert_eq!(state["setup_required"], false);
    let wrong = http(
        &server,
        "POST",
        "/api/v1/session",
        None,
        Some(json!({ "username": "anna", "password": "not the password" })),
    );
    assert_eq!(wrong.status, 401);
    let reply = http(
        &server,
        "POST",
        "/api/v1/session",
        None,
        Some(json!({ "username": "Anna", "password": "a long password" })),
    );
    assert_eq!(reply.status, 204);
    let cookie = reply
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let libraries = http(&server, "GET", "/api/v1/libraries", Some(&cookie), None).json();
    assert_eq!(libraries[0]["name"], "Smoke");
}

#[test]
fn non_loopback_bind_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_imgstow-server"))
        .args(["--bind", "0.0.0.0:0", "--data-dir"])
        .arg(data.path())
        .arg("--media-root")
        .arg(data.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("HTTPS address"));
}

#[test]
fn remote_mode_needs_tls_or_a_trusted_proxy() {
    let data = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_imgstow-server"))
        .args([
            "--bind",
            "0.0.0.0:0",
            "--public-url",
            "https://photos.example",
            "--data-dir",
        ])
        .arg(data.path())
        .arg("--media-root")
        .arg(data.path())
        .env_remove("IMGSTOW_TLS_CERT")
        .env_remove("IMGSTOW_TRUSTED_PROXIES")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("without TLS"));

    let output = Command::new(env!("CARGO_BIN_EXE_imgstow-server"))
        .args(["--public-url", "http://photos.example", "--data-dir"])
        .arg(data.path())
        .arg("--media-root")
        .arg(data.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("https://"));
}

/// Built-in TLS (ADR 0058) with the test-only certificate in `fixtures`.
#[test]
fn built_in_tls_serves_https_only() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let data = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_imgstow-server"))
        .args([
            "--bind",
            "127.0.0.1:0",
            "--public-url",
            "https://photos.example",
            "--data-dir",
        ])
        .arg(data.path())
        .arg("--media-root")
        .arg(data.path())
        .arg("--tls-cert")
        .arg(fixtures.join("test-only-cert.pem"))
        .arg("--tls-key")
        .arg(fixtures.join("test-only-key.pem"))
        .env_remove("IMGSTOW_SETUP_TOKEN")
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("server starts");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut addr = None;
    let mut setup = None;
    for line in lines.by_ref() {
        let line = line.unwrap();
        if let Some(rest) = line.split_once(" listening on ").map(|(_, r)| r.to_owned()) {
            addr = Some(
                rest.strip_prefix("https://")
                    .expect("an https address")
                    .parse::<SocketAddr>()
                    .unwrap(),
            );
        }
        if line.contains("/#setup=") {
            setup = Some(line);
            break;
        }
    }
    let server = Server {
        child,
        addr: addr.expect("listening line"),
        setup: None,
    };
    // People are sent to the public address.
    assert!(setup.unwrap().starts_with("https://photos.example/#setup="));

    // Plain HTTP gets no answer.
    let mut plain = TcpStream::connect(server.addr).unwrap();
    plain.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    plain
        .write_all(b"GET /api/v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut raw = Vec::new();
    let _ = plain.read_to_end(&mut raw);
    assert!(!raw.starts_with(b"HTTP/1.1 200"), "plain HTTP was served");

    // HTTPS with the certificate.
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls::pki_types::CertificateDer::pem_file_iter(fixtures.join("test-only-ca.pem")).unwrap() {
        roots.add(cert.unwrap()).unwrap();
    }
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from("localhost").unwrap();
    let connection = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
    let socket = TcpStream::connect(server.addr).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut tls = rustls::StreamOwned::new(connection, socket);
    let request = format!(
        "GET /api/v1/health HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
        server.addr.port()
    );
    tls.write_all(request.as_bytes()).unwrap();
    let mut raw = Vec::new();
    // The server may end without close_notify after `Connection: close`.
    let _ = tls.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
    assert!(text.starts_with("http/1.1 200"), "{text}");
    assert!(text.contains("strict-transport-security: max-age=31536000"), "{text}");
}

#[test]
fn a_second_server_on_the_same_data_directory_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let _first = start(data.path(), media.path());
    let output = Command::new(env!("CARGO_BIN_EXE_imgstow-server"))
        .args(["--bind", "127.0.0.1:0", "--data-dir"])
        .arg(data.path())
        .arg("--media-root")
        .arg(media.path())
        .env("RUST_LOG", "warn")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("another imgstow process"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_new_data_directory_is_private_to_the_user() {
    use std::os::unix::fs::PermissionsExt;
    let parent = tempfile::tempdir().unwrap();
    let data = parent.path().join("new/data");
    let media = tempfile::tempdir().unwrap();
    let _server = start(&data, media.path());
    let mode = std::fs::metadata(&data).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}

/// Signs in and returns the session cookie.
fn sign_in(server: &Server, username: &str, password: &str) -> String {
    let reply = http(
        server,
        "POST",
        "/api/v1/session",
        None,
        Some(json!({ "username": username, "password": password })),
    );
    assert!(
        matches!(reply.status, 200 | 204),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

/// Runs a backup command of the binary and returns its output.
fn backup_command(args: &[&std::ffi::OsStr]) -> std::process::Output {
    backup_command_on(None, args)
}

fn backup_command_on(database: Option<&str>, args: &[&std::ffi::OsStr]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_imgstow-server"));
    match database {
        Some(url) => command.env("IMGSTOW_DATABASE_URL", url),
        None => command.env_remove("IMGSTOW_DATABASE_URL"),
    };
    command
        .args(args)
        .env_remove("IMGSTOW_DATA_DIR")
        .env("RUST_LOG", "warn")
        .output()
        .expect("command runs")
}

/// The address of a new database on the test server of `IMGSTOW_TEST_POSTGRES`
/// (not created yet), or `None` without one.
fn postgres_database(name: &str) -> Option<String> {
    let admin = match std::env::var("IMGSTOW_TEST_POSTGRES") {
        Ok(url) if !url.is_empty() => url,
        _ => {
            assert!(
                std::env::var_os("IMGSTOW_REQUIRE_POSTGRES").is_none(),
                "IMGSTOW_REQUIRE_POSTGRES is set, but IMGSTOW_TEST_POSTGRES is not"
            );
            return None;
        }
    };
    let mut url = url::Url::parse(&admin).expect("IMGSTOW_TEST_POSTGRES is a URL");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    url.set_path(&format!("/imgstow_smoke_{name}_{}_{nanos}", std::process::id()));
    Some(url.to_string())
}

/// OPS-01.1/OPS-01.2 (ADR 0061): a library with media, ratings, tags and an
/// album is backed up through the API, checked, restored into a new data
/// directory and opened by a new server, which shows the same.
#[test]
fn a_backup_restores_into_a_new_installation() {
    backup_round_trip(None);
}

/// The same with the catalog in PostgreSQL (ADR 0063): the backup is a
/// `pg_dump` archive, restored into a new, empty database.
#[test]
fn a_backup_from_postgres_restores_into_a_new_database() {
    let Some(source) = postgres_database("source") else {
        return;
    };
    let created = backup_command_on(Some(&source), &["create-database".as_ref()]);
    assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));
    assert!(String::from_utf8_lossy(&created.stdout).contains("Created the empty catalog database"));
    backup_round_trip(Some(&source));
}

fn backup_round_trip(database: Option<&str>) {
    let snapshot = if database.is_some() {
        "catalog.pgdump"
    } else {
        "catalog.sqlite3"
    };
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for name in ["exif-full-rot6.jpg", "exif-south-west.jpg", "iptc-latin1.jpg"] {
        std::fs::copy(fixtures.join(name), media.path().join(name)).unwrap();
    }
    let backup_root = tempfile::tempdir().unwrap();
    let backups = backup_root.path().join("nightly");
    std::fs::create_dir(&backups).unwrap();

    let server = start_on(
        database,
        data.path(),
        media.path(),
        &["--backup-root".as_ref(), backup_root.path().as_os_str()],
    );
    let setup = server.setup.clone().unwrap();
    let reply = http(
        &server,
        "POST",
        "/api/v1/setup",
        None,
        Some(
            json!({ "setup_token": setup, "username": "anna", "display_name": "Anna", "password": "a long password" }),
        ),
    );
    assert_eq!(reply.status, 201);
    let cookie = sign_in(&server, "anna", "a long password");
    let cookie = Some(cookie.as_str());
    let library_id = http(
        &server,
        "POST",
        "/api/v1/libraries",
        cookie,
        Some(json!({ "name": "Family" })),
    )
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let folder = http(
        &server,
        "POST",
        &format!("/api/v1/libraries/{library_id}/folders"),
        cookie,
        Some(json!({ "path": media.path() })),
    )
    .json();
    let job = http(
        &server,
        "POST",
        &format!("/api/v1/folders/{}/scans", folder["id"].as_str().unwrap()),
        cookie,
        None,
    )
    .json();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let job = http(
            &server,
            "GET",
            &format!("/api/v1/jobs/{}", job["id"].as_str().unwrap()),
            cookie,
            None,
        )
        .json();
        if job["status"] != "running" {
            assert_eq!(job["status"], "succeeded", "{job}");
            break;
        }
        assert!(Instant::now() < deadline, "scan did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
    let assets_path = format!("/api/v1/libraries/{library_id}/assets");
    let page = http(&server, "GET", &assets_path, cookie, None).json();
    assert_eq!(page["total"], 3);
    let first = page["items"][0].clone();
    let reply = http(
        &server,
        "POST",
        &format!("/api/v1/libraries/{library_id}/assets/changes"),
        cookie,
        Some(json!({
            "items": [{ "id": first["id"], "revision": first["revision"] }],
            "rating": 4,
            "add_tags": ["Holiday / Lake"],
        })),
    );
    assert_eq!(reply.status, 200, "{}", String::from_utf8_lossy(&reply.body));
    let album = http(
        &server,
        "POST",
        &format!("/api/v1/libraries/{library_id}/albums"),
        cookie,
        Some(json!({ "name": "Best of", "kind": "album" })),
    )
    .json();
    let reply = http(
        &server,
        "POST",
        &format!("/api/v1/albums/{}/items", album["id"].as_str().unwrap()),
        cookie,
        Some(json!({ "add": [first["id"]] })),
    );
    assert_eq!(reply.status, 200, "{}", String::from_utf8_lossy(&reply.body));
    let before = http(&server, "GET", &assets_path, cookie, None).json();

    // Only backup roots and media roots, never other folders.
    let outside = tempfile::tempdir().unwrap();
    let reply = http(
        &server,
        "POST",
        "/api/v1/backups",
        cookie,
        Some(json!({ "target": outside.path() })),
    );
    assert_eq!(reply.status, 403, "{}", String::from_utf8_lossy(&reply.body));
    let reply = http(
        &server,
        "POST",
        "/api/v1/backups",
        cookie,
        Some(json!({ "target": backups })),
    );
    assert_eq!(reply.status, 201, "{}", String::from_utf8_lossy(&reply.body));
    let report = reply.json();
    let folder = std::path::PathBuf::from(report["path"].as_str().unwrap());
    assert!(folder.starts_with(dunce::canonicalize(&backups).unwrap()));
    let manifest = &report["manifest"];
    assert_eq!(manifest["tables"]["assets"], 3);
    assert_eq!(manifest["tables"]["users"], 1);
    assert!(
        manifest["tables"].get("user_sessions").is_none(),
        "sessions are not part of a backup"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(folder.join(snapshot)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the catalog holds password hashes");
    }
    drop(server);

    let check = backup_command(&["check-backup".as_ref(), folder.as_os_str()]);
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stderr));
    assert!(String::from_utf8_lossy(&check.stdout).contains("is sound"));

    // A changed snapshot is found before anything is restored.
    let tampered = tempfile::tempdir().unwrap();
    for name in [snapshot, "manifest.json"] {
        std::fs::copy(folder.join(name), tampered.path().join(name)).unwrap();
    }
    let mut bytes = std::fs::read(tampered.path().join(snapshot)).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(tampered.path().join(snapshot), bytes).unwrap();
    let empty = tempfile::tempdir().unwrap();
    let refused = backup_command_on(
        database,
        &[
            "restore".as_ref(),
            tampered.path().as_os_str(),
            "--data-dir".as_ref(),
            empty.path().as_os_str(),
        ],
    );
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("does not match the manifest"));
    assert!(!empty.path().join(snapshot).exists());

    // Never over an existing catalog.
    let refused = backup_command_on(
        database,
        &[
            "restore".as_ref(),
            folder.as_os_str(),
            "--data-dir".as_ref(),
            data.path().as_os_str(),
        ],
    );
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("already holds a catalog") || stderr.contains("is not empty"),
        "{stderr}"
    );

    // A backup from PostgreSQL goes into a new, empty database; one from
    // SQLite into a new data directory.
    let restored = tempfile::tempdir().unwrap();
    let target = restored.path().join("data");
    let target_database = database.map(|_| {
        let url = postgres_database("restored").unwrap();
        let created = backup_command_on(Some(&url), &["create-database".as_ref()]);
        assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));
        url
    });
    let done = backup_command_on(
        target_database.as_deref(),
        &[
            "restore".as_ref(),
            folder.as_os_str(),
            "--data-dir".as_ref(),
            target.as_os_str(),
        ],
    );
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    assert!(String::from_utf8_lossy(&done.stdout).contains("every row count matches"));

    // The new installation: no setup link, the old session is gone, the
    // account signs in and finds everything as it was.
    let server = start_on(target_database.as_deref(), &target, media.path(), &[]);
    assert!(server.setup.is_none(), "the restored accounts are there");
    let old = http(&server, "GET", &assets_path, cookie, None);
    assert_eq!(old.status, 401, "sessions are not restored");
    let cookie = sign_in(&server, "anna", "a long password");
    let cookie = Some(cookie.as_str());
    let after = http(&server, "GET", &assets_path, cookie, None).json();
    assert_eq!(after, before);
    let detail = http(
        &server,
        "GET",
        &format!("/api/v1/assets/{}", first["id"].as_str().unwrap()),
        cookie,
        None,
    )
    .json();
    assert_eq!(detail["rating"], 4);
    assert!(detail["tags"].to_string().contains("Lake"), "{detail}");
    let albums = http(
        &server,
        "GET",
        &format!("/api/v1/libraries/{library_id}/albums"),
        cookie,
        None,
    )
    .json();
    assert_eq!(albums[0]["name"], "Best of");
    assert_eq!(albums[0]["count"], 1, "{albums}");
}

/// Version compatibility (M5 gate): a catalog written by the M4 server
/// (schema 0032, before accounts; `tests/fixtures/catalogs`) is migrated
/// forward by this server. The first administrator takes over its library
/// with media, ratings, flag, favourite, tags and album, even though the
/// originals are no longer at their old place.
#[test]
fn a_catalog_of_m4_is_taken_over() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/catalogs/m4-catalog.sqlite3");
    std::fs::copy(&fixture, data.path().join("catalog.sqlite3")).unwrap();

    let server = start(data.path(), media.path());
    let setup = server
        .setup
        .clone()
        .expect("a catalog without accounts asks for the first administrator");
    let reply = http(
        &server,
        "POST",
        "/api/v1/setup",
        None,
        Some(
            json!({ "setup_token": setup, "username": "anna", "display_name": "Anna", "password": "a long password" }),
        ),
    );
    assert_eq!(reply.status, 201, "{}", String::from_utf8_lossy(&reply.body));
    let cookie = sign_in(&server, "anna", "a long password");
    let cookie = Some(cookie.as_str());

    let libraries = http(&server, "GET", "/api/v1/libraries", cookie, None).json();
    assert_eq!(libraries.as_array().unwrap().len(), 1, "{libraries}");
    assert_eq!(libraries[0]["name"], "Family");
    let library_id = libraries[0]["id"].as_str().unwrap();
    let page = http(
        &server,
        "GET",
        &format!("/api/v1/libraries/{library_id}/assets"),
        cookie,
        None,
    )
    .json();
    assert_eq!(page["total"], 3, "{page}");
    let items = page["items"].as_array().unwrap();
    let rated = items.iter().find(|a| a["rating"] == 4).expect("the rated photo");
    assert_eq!(rated["flag"], "pick");
    assert_eq!(items.iter().filter(|a| a["favorite"] == true).count(), 1);
    let detail = http(
        &server,
        "GET",
        &format!("/api/v1/assets/{}", rated["id"].as_str().unwrap()),
        cookie,
        None,
    )
    .json();
    assert!(detail["tags"].to_string().contains("Lake"), "{detail}");
    let albums = http(
        &server,
        "GET",
        &format!("/api/v1/libraries/{library_id}/albums"),
        cookie,
        None,
    )
    .json();
    assert_eq!(albums[0]["name"], "Best of");
    assert_eq!(albums[0]["count"], 2, "{albums}");

    // The migrated catalog backs up like any other.
    let reply = http(
        &server,
        "POST",
        "/api/v1/backups",
        cookie,
        Some(json!({ "target": media.path() })),
    );
    assert_eq!(reply.status, 201, "{}", String::from_utf8_lossy(&reply.body));
    assert_eq!(reply.json()["manifest"]["tables"]["assets"], 3);
}

/// Robustness (M5 gate): two people change ratings at the same moment while
/// the server is killed without warning. After a restart every change the
/// server confirmed is there (a later, unconfirmed one may have landed
/// too), no medium went back to an older revision, and the catalog is
/// sound: its backup passes SQLite's integrity check.
#[test]
fn confirmed_changes_survive_a_crash_with_two_people() {
    crash_with_two_people(None);
}

/// The same with the catalog in PostgreSQL (M6 step 7): the killed server's
/// session and its advisory lock end with its connections, a new server
/// takes the catalog over, and the catalog backs up with `pg_dump`.
#[test]
fn confirmed_changes_survive_a_crash_on_postgres() {
    let Some(database) = postgres_database("crash") else {
        return;
    };
    let created = backup_command_on(Some(&database), &["create-database".as_ref()]);
    assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));
    crash_with_two_people(Some(&database));
}

fn crash_with_two_people(database: Option<&str>) {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for name in ["exif-full-rot6.jpg", "exif-south-west.jpg", "iptc-latin1.jpg"] {
        std::fs::copy(fixtures.join(name), media.path().join(name)).unwrap();
    }
    let mut server = start_on(database, data.path(), media.path(), &[]);
    let setup = server.setup.clone().unwrap();
    let reply = http(
        &server,
        "POST",
        "/api/v1/setup",
        None,
        Some(
            json!({ "setup_token": setup, "username": "anna", "display_name": "Anna", "password": "a long password" }),
        ),
    );
    assert_eq!(reply.status, 201);
    let anna = sign_in(&server, "anna", "a long password");
    let reply = http(
        &server,
        "POST",
        "/api/v1/users",
        Some(&anna),
        Some(json!({ "username": "ben", "display_name": "Ben", "password": "ben's long password" })),
    );
    assert_eq!(reply.status, 201, "{}", String::from_utf8_lossy(&reply.body));
    let library_id = http(
        &server,
        "POST",
        "/api/v1/libraries",
        Some(&anna),
        Some(json!({ "name": "Family" })),
    )
    .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let reply = http(
        &server,
        "PUT",
        &format!("/api/v1/libraries/{library_id}/members"),
        Some(&anna),
        Some(json!({ "username": "ben", "role": "editor" })),
    );
    assert_eq!(reply.status, 200, "{}", String::from_utf8_lossy(&reply.body));
    let folder = http(
        &server,
        "POST",
        &format!("/api/v1/libraries/{library_id}/folders"),
        Some(&anna),
        Some(json!({ "path": media.path() })),
    )
    .json();
    let job = http(
        &server,
        "POST",
        &format!("/api/v1/folders/{}/scans", folder["id"].as_str().unwrap()),
        Some(&anna),
        None,
    )
    .json();
    let deadline = Instant::now() + Duration::from_secs(60);
    while http(
        &server,
        "GET",
        &format!("/api/v1/jobs/{}", job["id"].as_str().unwrap()),
        Some(&anna),
        None,
    )
    .json()["status"]
        == "running"
    {
        assert!(Instant::now() < deadline, "scan did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
    let ben = sign_in(&server, "ben", "ben's long password");
    let assets_path = format!("/api/v1/libraries/{library_id}/assets");
    let ids: Vec<String> = http(&server, "GET", &assets_path, Some(&anna), None).json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 3);

    // Both rate media at the same time, always from the revision they last
    // saw; confirmed changes are noted as (asset, revision, rating).
    let addr = server.addr;
    let changes = format!("/api/v1/libraries/{library_id}/assets/changes");
    let writers: Vec<_> = [anna.clone(), ben]
        .into_iter()
        .enumerate()
        .map(|(who, cookie)| {
            let ids = ids.clone();
            let changes = changes.clone();
            let assets_path = assets_path.clone();
            std::thread::spawn(move || {
                let mut confirmed = Vec::new();
                for round in 0.. {
                    let Some(page) = try_http(addr, "GET", &assets_path, Some(&cookie), None) else {
                        break;
                    };
                    let Ok(page) = serde_json::from_slice::<Value>(&page.body) else {
                        break;
                    };
                    // Anna rates the first medium, Ben the other two: own
                    // marks (ADR 0056) then equal the shared ones.
                    let id = if who == 0 { &ids[0] } else { &ids[1 + round % 2] };
                    let Some(asset) = page["items"].as_array().and_then(|a| a.iter().find(|x| x["id"] == *id)) else {
                        break;
                    };
                    let rating = (round % 5 + 1) as u64;
                    let body = json!({
                        "items": [{ "id": id, "revision": asset["revision"] }],
                        "rating": rating,
                    });
                    let Some(reply) = try_http(addr, "POST", &changes, Some(&cookie), Some(body)) else {
                        break;
                    };
                    if reply.status != 200 {
                        break;
                    }
                    let Ok(result) = serde_json::from_slice::<Value>(&reply.body) else {
                        break;
                    };
                    for done in result["updated"].as_array().into_iter().flatten() {
                        confirmed.push((id.clone(), done["revision"].as_u64().unwrap(), rating));
                    }
                }
                confirmed
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(1500));
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    let confirmed: Vec<(String, u64, u64)> = writers.into_iter().flat_map(|w| w.join().unwrap()).collect();
    assert!(
        confirmed.len() >= 10,
        "too few changes before the crash: {}",
        confirmed.len()
    );
    drop(server);

    let server = start_on(database, data.path(), media.path(), &[]);
    let anna = sign_in(&server, "anna", "a long password");
    let page = http(&server, "GET", &assets_path, Some(&anna), None).json();
    for id in &ids {
        let asset = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == *id)
            .unwrap();
        let revision = asset["revision"].as_u64().unwrap();
        let Some(last) = confirmed.iter().filter(|c| &c.0 == id).max_by_key(|c| c.1) else {
            continue;
        };
        assert!(
            revision >= last.1,
            "{id} went back from revision {} to {revision}",
            last.1
        );
        if revision == last.1 {
            assert_eq!(asset["rating"], last.2, "{id} lost its confirmed rating");
        }
    }
    let reply = http(
        &server,
        "POST",
        "/api/v1/backups",
        Some(&anna),
        Some(json!({ "target": media.path() })),
    );
    assert_eq!(
        reply.status,
        201,
        "the catalog is sound: {}",
        String::from_utf8_lossy(&reply.body)
    );
}
