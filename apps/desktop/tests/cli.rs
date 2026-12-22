//! The desktop app's commands without a window (ADR 0061, ADR 0069): a
//! backup made by the app is checked and restored with the app's own
//! program, so that people on Windows and macOS, who have no
//! `imgstow-server`, can restore too.

use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::HostOptions;
use std::path::Path;
use std::process::Command;

fn run(args: &[&std::ffi::OsStr], data_home: &Path) -> (bool, serde_json::Value) {
    let report = tempfile::NamedTempFile::new().unwrap();
    let mut all: Vec<&std::ffi::OsStr> = args.to_vec();
    all.insert(2, report.path().as_os_str());
    let output = Command::new(env!("CARGO_BIN_EXE_imgstow-desktop"))
        .args(&all)
        .env("XDG_DATA_HOME", data_home)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(report.path()).unwrap();
    (output.status.success(), serde_json::from_str(&text).unwrap())
}

#[test]
fn a_backup_of_the_app_is_checked_and_restored_by_the_app() {
    let data = tempfile::tempdir().unwrap();
    let backups = tempfile::tempdir().unwrap();
    let backup = tauri::async_runtime::block_on(async {
        let host = imgstow_server::start(
            HostOptions {
                data_dir: data.path().to_path_buf(),
                bind: ([127, 0, 0, 1], 0).into(),
                remote: None,
                folder_policy: FolderPolicy::AnyLocalFolder,
                backup_roots: Vec::new(),
                tools_dir: None,
                auth: imgstow_server::HostAuth::AccessKey(AccessKey::generate()),
                limits: imgstow_server::Limits::default(),
                s3_endpoints: imgstow_server::EndpointPolicy::default(),
                database_url: None,
            },
            std::future::pending(),
        )
        .await
        .unwrap();
        host.app.create_library("Family").await.unwrap();
        let report = host.app.create_backup(backups.path().to_str().unwrap()).await.unwrap();
        host.shutdown().await.unwrap();
        report.path
    });

    let home = tempfile::tempdir().unwrap();
    let (ok, checked) = run(&["--check-backup".as_ref(), backup.as_ref()], home.path());
    assert!(ok, "{checked}");
    assert!(checked["rows"].as_u64().unwrap() > 0, "{checked}");

    // Into the app's data folder (on Linux below XDG_DATA_HOME), or one named.
    let named = home.path().join("restored");
    let target: Vec<&std::ffi::OsStr> = if cfg!(target_os = "linux") {
        vec!["--restore".as_ref(), backup.as_ref()]
    } else {
        vec!["--restore".as_ref(), backup.as_ref(), named.as_os_str()]
    };
    let (ok, restored) = run(&target, home.path());
    assert!(ok, "{restored}");
    let place = Path::new(restored["data_dir"].as_str().unwrap()).to_path_buf();
    if cfg!(target_os = "linux") {
        assert_eq!(place, home.path().join("imgstow.desktop"));
    }
    assert!(place.join("catalog.sqlite3").is_file());

    // Never over a catalog that is there.
    let (ok, refused) = run(&target, home.path());
    assert!(!ok);
    assert!(
        refused["error"].as_str().unwrap().contains("already holds a catalog"),
        "{refused}"
    );

    // A folder that is no backup.
    let (ok, wrong) = run(&["--check-backup".as_ref(), home.path().as_os_str()], home.path());
    assert!(!ok, "{wrong}");
}
