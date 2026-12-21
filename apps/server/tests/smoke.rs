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
    let mut child = Command::new(env!("CARGO_BIN_EXE_imgstow-server"))
        .args(["--bind", "127.0.0.1:0", "--data-dir"])
        .arg(data)
        .arg("--media-root")
        .arg(media)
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
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nX-Imgstow-Request: 1\r\nConnection: close\r\n",
        addr = server.addr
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
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();

    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("complete response head");
    let head = String::from_utf8(raw[..split].to_vec()).unwrap();
    let mut body = raw[split + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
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
    Reply { status, headers, body }
}

fn dechunk(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let line_end = data.windows(2).position(|w| w == b"\r\n").unwrap();
        let size = usize::from_str_radix(std::str::from_utf8(&data[..line_end]).unwrap().trim(), 16).unwrap();
        data = &data[line_end + 2..];
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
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
