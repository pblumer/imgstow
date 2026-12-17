fn main() {
    // Declares the app's own IPC commands so that capabilities must grant them
    // explicitly (permission `allow-select-folder`).
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&["select_folder"]));
    if let Err(err) = tauri_build::try_build(attributes) {
        panic!("tauri build step failed: {err:#}");
    }
}
