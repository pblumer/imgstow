fn main() {
    // Declares the app's own IPC commands so that capabilities must grant them
    // explicitly (permissions `allow-<command>`).
    let attributes = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
        "select_folder",
        "list_servers",
        "add_server",
        "remove_server",
        "open_server",
    ]));
    if let Err(err) = tauri_build::try_build(attributes) {
        panic!("tauri build step failed: {err:#}");
    }
}
