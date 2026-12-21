//! imgstow desktop: starts the API on a random loopback port (same wiring as the
//! headless server) and shows the shared web UI in a Tauri window.
//!
//! Security model: the window loads only the embedded API's origin (navigation
//! elsewhere is blocked) and signs in with a per-start access key passed in the
//! URL fragment. The only IPC command is `select_folder`, granted to that origin
//! by `capabilities/main.json`. CSP and other headers come from the API server.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::{HostOptions, RunningHost};
use std::sync::Mutex;
use tauri::{Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder};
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

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![select_folder])
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            restrict_to_user(&data_dir);
            let tools_dir = app
                .path()
                .resource_dir()
                .ok()
                .map(|dir| dir.join("tools"))
                .filter(|dir| dir.is_dir());
            let options = HostOptions {
                data_dir,
                bind: ([127, 0, 0, 1], 0).into(),
                remote: None,
                folder_policy: FolderPolicy::AnyLocalFolder,
                tools_dir,
                auth: imgstow_server::HostAuth::AccessKey(AccessKey::generate()),
                limits: imgstow_server::Limits::default(),
                s3_endpoints: imgstow_server::EndpointPolicy::default(),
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
