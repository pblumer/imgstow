//! Commands of the desktop app without a window. A window app on Windows has
//! no console, so each writes a JSON report to the file it is given (and
//! prints it where there is a console).
//!
//! - `--self-test <report>`: starts the embedded API with an empty data
//!   folder, asks it for its health over loopback and reports the media
//!   tools; for the smoke tests of the packages (ADR 0069).
//! - `--check-backup <backup> <report>`: checks a backup (manifest,
//!   SHA-256, integrity, rows) without changing anything (ADR 0061).
//! - `--restore <backup> <report> [<data folder>]`: restores a backup into
//!   the app's data folder, which must not hold a catalog yet: rename the
//!   old folder first. The app must not run.

use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::HostOptions;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Runs a command given on the command line; `None` when there is none and
/// the window should open.
pub fn run(args: &[std::ffi::OsString]) -> Option<i32> {
    let command = args.get(1)?.to_str()?;
    let arg = |i: usize| args.get(i).map(PathBuf::from);
    let usage = |text: &str| {
        eprintln!("usage: imgstow-desktop {text}");
        Some(2)
    };
    match command {
        "--self-test" => {
            let Some(report) = arg(2) else {
                return usage("--self-test <report.json>");
            };
            let tools_dir = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("tools")))
                .filter(|dir| dir.is_dir());
            let data_dir = std::env::temp_dir().join(format!("imgstow-self-test-{}", uuid::Uuid::now_v7().simple()));
            let result = tauri::async_runtime::block_on(self_test(data_dir.clone(), tools_dir));
            let _ = std::fs::remove_dir_all(&data_dir);
            Some(report_to(&report, result))
        }
        "--check-backup" => {
            let (Some(backup), Some(report)) = (arg(2), arg(3)) else {
                return usage("--check-backup <backup folder> <report.json>");
            };
            let result = tauri::async_runtime::block_on(async {
                let checked = imgstow_server::restore::check_backup(&backup).await?;
                let m = &checked.manifest;
                Ok(serde_json::json!({
                    "ok": true,
                    "backup": backup,
                    "imgstow_version": m.imgstow_version,
                    "created_at": m.created_at.to_string(),
                    "schema_version": m.schema_version,
                    "tables": m.tables.len(),
                    "rows": m.tables.values().sum::<u64>(),
                }))
            });
            Some(report_to(&report, result))
        }
        "--restore" => {
            let (Some(backup), Some(report)) = (arg(2), arg(3)) else {
                return usage("--restore <backup folder> <report.json> [<data folder>]");
            };
            let Some(data_dir) = arg(4).or_else(app_data_dir) else {
                return Some(report_to(
                    &report,
                    Err(anyhow::anyhow!(
                        "the app's data folder is unknown here; name it as the last argument"
                    )),
                ));
            };
            let result = tauri::async_runtime::block_on(async {
                let restored = imgstow_server::restore::restore(&backup, &data_dir).await?;
                Ok(serde_json::json!({
                    "ok": true,
                    "backup": backup,
                    "data_dir": data_dir,
                    "created_at": restored.manifest.created_at.to_string(),
                    "schema_version": restored.schema_version,
                    "tables": restored.tables.len(),
                    "sessions_ended": restored.sessions_ended,
                    "next": "start imgstow; enter the credentials of S3 storages again; thumbnails are made again",
                }))
            });
            Some(report_to(&report, result))
        }
        _ => None,
    }
}

/// The data folder Tauri gives the app (`app_data_dir`): the platform's data
/// folder and the app's identifier.
fn app_data_dir() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        env("APPDATA")?
    } else if cfg!(target_os = "macos") {
        env("HOME")?.join("Library").join("Application Support")
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local").join("share")))?
    };
    Some(base.join(IDENTIFIER))
}

/// `identifier` of tauri.conf.json.
const IDENTIFIER: &str = "imgstow.desktop";

/// Writes the report (and prints it); 0 when the command succeeded.
fn report_to(report: &Path, result: anyhow::Result<serde_json::Value>) -> i32 {
    let (code, body) = match result {
        Ok(found) => (0, found),
        Err(err) => (1, serde_json::json!({ "ok": false, "error": format!("{err:#}") })),
    };
    let text = format!("{body:#}\n");
    print!("{text}");
    match std::fs::write(report, text) {
        Ok(()) => code,
        Err(err) => {
            eprintln!("cannot write {}: {err}", report.display());
            2
        }
    }
}

async fn self_test(data_dir: PathBuf, tools_dir: Option<PathBuf>) -> anyhow::Result<serde_json::Value> {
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
