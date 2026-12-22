//! imgstow desktop: starts the API on a random loopback port (same wiring as the
//! headless server) and shows the shared web UI in a Tauri window.
//!
//! Security model: the window loads only the embedded API's origin (navigation
//! elsewhere is blocked) and signs in with a per-start access key passed in the
//! URL fragment. Its IPC commands (`select_folder` and the server list) are
//! granted to that window and origin only by `capabilities/main.json`. CSP and
//! other headers come from the API server.
//!
//! Servers (ADR 0059) open in windows of their own (`server-<id>`) with the
//! server's web UI: no capability, navigation limited to the server's origin.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod self_test;
mod servers;

use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::probe::{ServerAddress, probe};
use imgstow_server::{HostOptions, RunningHost};
use servers::{SavedServer, ServerList, window_label};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

struct Host(Mutex<Option<RunningHost>>);

/// Opens the native folder dialog. Returns `None` when the user cancels.
#[tauri::command]
async fn select_folder(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let picked = tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_folder())
        .await
        .map_err(|e| e.to_string())?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned()))
}

/// The saved servers.
#[tauri::command]
fn list_servers(servers: State<'_, ServerList>) -> Vec<SavedServer> {
    servers.all()
}

/// Checks a server (address, answer, imgstow, API) and saves it.
#[tauri::command]
async fn add_server(servers: State<'_, ServerList>, name: String, address: String) -> Result<SavedServer, String> {
    let (name, address) = servers.validate(&name, &address)?;
    probe(&address, &[]).await.map_err(|e| e.to_string())?;
    servers.add(uuid::Uuid::now_v7().simple().to_string(), name, &address)
}

/// Removes a server from the list and closes its window.
#[tauri::command]
fn remove_server(app: AppHandle, servers: State<'_, ServerList>, id: String) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(&window_label(&id)) {
        let _ = window.close();
    }
    servers.remove(&id)
}

/// Opens a server in its own window (or brings it to the front), after
/// checking that it answers with a compatible API.
#[tauri::command]
async fn open_server(app: AppHandle, servers: State<'_, ServerList>, id: String) -> Result<(), String> {
    let server = servers.get(&id).ok_or("this server is no longer in the list")?;
    let label = window_label(&id);
    if let Some(window) = app.get_webview_window(&label) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let address = ServerAddress::parse(&server.address)?;
    probe(&address, &[]).await.map_err(|e| e.to_string())?;
    let url: Url = format!("{}/", address.origin())
        .parse()
        .map_err(|_| "invalid address")?;
    let host = url.host_str().unwrap_or_default().to_owned();
    let origin = url.origin();
    WebviewWindowBuilder::new(&app, label, WebviewUrl::External(url))
        .title(format!("{} ({host}) · imgstow server", server.name))
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0)
        .on_navigation(move |target| target.origin() == origin)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The app data directory belongs to imgstow: keep catalog and thumbnails
/// private to the current user (Unix: 0700). Other platforms rely on the
/// per-user profile folder.
fn restrict_to_user(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::create_dir_all(dir).is_ok()
            && let Err(err) = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        {
            tracing::warn!(path = %dir.display(), error = %err, "cannot restrict the data directory");
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();

    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "--self-test") {
        let Some(report) = args.get(2) else {
            eprintln!("usage: imgstow-desktop --self-test <report.json>");
            std::process::exit(2);
        };
        let tools_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("tools")))
            .filter(|dir| dir.is_dir());
        std::process::exit(self_test::run(std::path::Path::new(report), tools_dir));
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            select_folder,
            list_servers,
            add_server,
            remove_server,
            open_server
        ])
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            restrict_to_user(&data_dir);
            app.manage(ServerList::load(&data_dir));
            // Bundled tools, else a `tools` folder in the data folder where
            // people can put tools that are not installed system-wide (such
            // as libvips from its Windows archive); then PATH and the
            // package managers' folders (`find_tool`).
            let tools_dir = app
                .path()
                .resource_dir()
                .ok()
                .map(|dir| dir.join("tools"))
                .filter(|dir| dir.is_dir())
                .or_else(|| Some(data_dir.join("tools")).filter(|dir| dir.is_dir()));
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
            let host = match tauri::async_runtime::block_on(imgstow_server::start(options, std::future::pending())) {
                Ok(host) => host,
                Err(err) => {
                    // Without a window the user would see nothing; e.g. a second
                    // instance finds the data directory locked.
                    app.dialog()
                        .message(format!("{err:#}"))
                        .title("imgstow could not start")
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                    return Err(err.into());
                }
            };
            let url: Url = host.login_url().parse()?;
            let origin = url.origin();
            tracing::info!(addr = %host.addr, "embedded API started");

            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("imgstow")
                .inner_size(1280.0, 820.0)
                .min_inner_size(720.0, 480.0)
                .on_navigation(move |target| target.origin() == origin)
                .build()?;
            app.manage(Host(Mutex::new(Some(host))));
            Ok(())
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(err) => {
            eprintln!("imgstow could not start: {err}");
            std::process::exit(1);
        }
    };

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            let host = handle
                .try_state::<Host>()
                .and_then(|state| state.0.lock().ok().and_then(|mut guard| guard.take()));
            if let Some(host) = host
                && let Err(err) = tauri::async_runtime::block_on(host.shutdown())
            {
                tracing::warn!(error = %err, "embedded API did not shut down cleanly");
            }
        }
    });
}
