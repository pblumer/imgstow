//! `imgstow-desktop --self-test <report.json>`: checks an installed app
//! without a window, for the smoke tests of the packages (ADR 0069). It
//! starts the embedded API with an empty data folder, asks it for its health
//! over loopback and writes what it found, including the media tools, to
//! the report. A window app on Windows has no console, hence the file.

use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::HostOptions;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Runs the check and writes the report; the exit code says whether the API
/// answered.
pub fn run(report: &Path, tools_dir: Option<PathBuf>) -> i32 {
    let data_dir = std::env::temp_dir().join(format!("imgstow-self-test-{}", uuid::Uuid::now_v7().simple()));
    let result = tauri::async_runtime::block_on(check(data_dir.clone(), tools_dir));
    let _ = std::fs::remove_dir_all(&data_dir);
    let (code, body) = match result {
        Ok(found) => (0, found),
        Err(err) => (1, serde_json::json!({ "ok": false, "error": format!("{err:#}") })),
    };
    match std::fs::write(report, format!("{body:#}\n")) {
        Ok(()) => code,
        Err(err) => {
            eprintln!("cannot write {}: {err}", report.display());
            2
        }
    }
}

async fn check(data_dir: PathBuf, tools_dir: Option<PathBuf>) -> anyhow::Result<serde_json::Value> {
    let options = HostOptions {
        data_dir,
        bind: ([127, 0, 0, 1], 0).into(),
        remote: None,
        folder_policy: FolderPolicy::AnyLocalFolder,
        backup_roots: Vec::new(),
        tools_dir,
        auth: imgstow_server::HostAuth::AccessKey(AccessKey::generate()),
        limits: imgstow_server::Limits::default(),
        s3_endpoints: imgstow_server::EndpointPolicy::default(),
        database_url: None,
    };
    let host = imgstow_server::start(options, std::future::pending()).await?;
    let addr = host.addr;
    let health = tauri::async_runtime::spawn_blocking(move || health(addr)).await??;
    let tools = host.app.media_tools().await;
    host.shutdown().await?;
    Ok(serde_json::json!({ "ok": true, "health": health, "tools": tools }))
}

/// `GET /api/v1/health` over plain HTTP/1.1 on loopback.
fn health(addr: std::net::SocketAddr) -> anyhow::Result<serde_json::Value> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        stream,
        "GET /api/v1/health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let (head, body) = answer
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow::anyhow!("no HTTP answer"))?;
    anyhow::ensure!(
        head.starts_with("HTTP/1.1 200"),
        "health answered {}",
        head.lines().next().unwrap_or("")
    );
    Ok(serde_json::from_str(body.trim())?)
}
