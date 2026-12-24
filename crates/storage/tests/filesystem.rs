//! Integration tests of the file system provider against real directory trees.

use imgstow_application::AppError;
use imgstow_application::model::{FileDeletion, ProviderKind, StorageRoot};
use imgstow_application::ports::{RootMarker, ScanEvent, StorageProvider};
use imgstow_domain::{AccessMode, Availability, LibraryId, MediaFormat, RelativeMediaPath, StorageRootId};
use imgstow_storage::FilesystemStorage;
use std::fs;
use std::path::Path;
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

fn root_for(dir: &Path) -> StorageRoot {
    let location = dunce::canonicalize(dir).unwrap().to_str().unwrap().to_owned();
    StorageRoot {
        id: StorageRootId::new(),
        library_id: LibraryId::new(),
        provider: ProviderKind::Filesystem,
        location,
        display_name: "test".into(),
        access_mode: AccessMode::ReadOnly,
        availability: Availability::Online,
        created_at: OffsetDateTime::now_utc(),
        last_scan_at: None,
        scan_filter: imgstow_domain::ScanFilter::default(),
        auto_scan_minutes: None,
        connection: None,
    }
}

fn write(base: &Path, rel: &str, content: &[u8]) {
    let path = base.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

async fn collect(storage: &FilesystemStorage, root: &StorageRoot) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let walker = {
        let storage = storage.clone();
        let root = root.clone();
        tokio::spawn(async move { storage.scan(&root, tx, CancellationToken::new()).await })
    };
    let (mut files, mut problems, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    while let Some(event) = rx.recv().await {
        match event {
            ScanEvent::File(f) => files.push(f.path.as_str().to_owned()),
            ScanEvent::Problem { item, .. } => problems.push(item),
            ScanEvent::Skipped { item, .. } => skipped.push(item),
        }
    }
    walker.await.unwrap().unwrap();
    (files, problems, skipped)
}

/// Unix only for now: Windows symlinks need extra privileges; see the platform matrix.
#[cfg(unix)]
#[tokio::test]
async fn scan_finds_media_and_skips_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let base = dir.path();
    write(base, "2023/Trip/IMG_0001.JPG", b"jpeg");
    write(base, "2023/clip.mov", b"mov");
    write(base, "raw/DSC_1.NEF", b"nef");
    write(base, "notes.txt", b"text");
    write(base, ".hidden/secret.jpg", b"x");
    write(base, "2023/.DS_Store.jpg", b"x");
    write(base, "@eaDir/IMG_0001.JPG/SYNOPHOTO_THUMB_XL.jpg", b"x");
    write(base, "$RECYCLE.BIN/old.jpg", b"x");
    write(outside.path(), "escape.jpg", b"outside");
    std::os::unix::fs::symlink(outside.path().join("escape.jpg"), base.join("link.jpg")).unwrap();
    std::os::unix::fs::symlink(outside.path(), base.join("linked-folder")).unwrap();
    std::os::unix::fs::symlink(base, base.join("2023/loop")).unwrap();

    let storage = FilesystemStorage::new();
    let root = root_for(base);
    let (files, problems, skipped) = collect(&storage, &root).await;
    // Sorted by byte order per folder; links, hidden and system folders and non-media are absent.
    assert_eq!(files, ["2023/Trip/IMG_0001.JPG", "2023/clip.mov", "raw/DSC_1.NEF"]);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(skipped.is_empty(), "{skipped:?}");
}

#[tokio::test]
async fn discovered_files_carry_format_size_and_mtime() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "a.heic", b"12345");
    let storage = FilesystemStorage::new();
    let root = root_for(dir.path());
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    storage.scan(&root, tx, CancellationToken::new()).await.unwrap();
    let Some(ScanEvent::File(file)) = rx.recv().await else {
        panic!("expected a file")
    };
    assert_eq!(file.format, MediaFormat::Heif);
    assert_eq!(file.size_bytes, 5);
    let mtime = fs::metadata(dir.path().join("a.heic")).unwrap().modified().unwrap();
    assert_eq!(file.modified_at, Some(OffsetDateTime::from(mtime)));
}

/// Unix only for now: Windows symlinks need extra privileges; see the platform matrix.
#[cfg(unix)]
#[tokio::test]
async fn unreadable_folder_is_a_problem_and_non_utf8_name_is_skipped() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    write(base, "ok.jpg", b"x");
    write(base, "locked/inside.jpg", b"x");
    // APFS and other Unicode-only file systems refuse such names (EILSEQ).
    let bad_name = fs::write(base.join(std::ffi::OsStr::from_bytes(b"bad\xff.jpg")), b"x").is_ok();
    fs::set_permissions(base.join("locked"), std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();

    // Privileged users (e.g. root in containers) can still read mode-000 folders.
    let lock_effective = fs::read_dir(base.join("locked")).is_err();

    let storage = FilesystemStorage::new();
    let (files, problems, skipped) = collect(&storage, &root_for(base)).await;
    fs::set_permissions(base.join("locked"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    if lock_effective {
        assert_eq!(files, ["ok.jpg"]);
        assert_eq!(problems, ["locked"]);
    }
    if bad_name {
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].starts_with("bad"));
    } else {
        eprintln!("non-UTF-8 name not testable: the file system refuses it");
        assert!(skipped.is_empty());
    }
}

#[tokio::test]
async fn sha256_streams_the_original() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "abc.jpg", b"abc");
    let big = vec![7u8; 3 * 1024 * 1024 + 17];
    write(dir.path(), "big.jpg", &big);
    let storage = FilesystemStorage::new();
    let root = root_for(dir.path());
    let abc = storage
        .sha256(&root, &RelativeMediaPath::new("abc.jpg").unwrap())
        .await
        .unwrap();
    assert_eq!(abc, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let hash = storage
        .sha256(&root, &RelativeMediaPath::new("big.jpg").unwrap())
        .await
        .unwrap();
    assert_eq!(hash.len(), 64);
}

/// Unix only for now: Windows symlinks need extra privileges; see the platform matrix.
#[cfg(unix)]
#[tokio::test]
async fn local_file_is_confined_to_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let base = dir.path();
    write(base, "in/photo.jpg", b"x");
    write(outside.path(), "escape.jpg", b"x");
    std::os::unix::fs::symlink(outside.path().join("escape.jpg"), base.join("link.jpg")).unwrap();
    std::os::unix::fs::symlink(outside.path(), base.join("dirlink")).unwrap();
    std::os::unix::fs::symlink(base.join("in/photo.jpg"), base.join("inner-link.jpg")).unwrap();

    let storage = FilesystemStorage::new();
    let root = root_for(base);
    let ok = storage
        .local_file(&root, &RelativeMediaPath::new("in/photo.jpg").unwrap())
        .await
        .unwrap();
    assert!(ok.starts_with(&root.location));

    for escape in ["link.jpg", "dirlink/escape.jpg"] {
        let err = storage
            .local_file(&root, &RelativeMediaPath::new(escape).unwrap())
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)), "{escape}: {err:?}");
        let err = storage
            .sha256(&root, &RelativeMediaPath::new(escape).unwrap())
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)), "{escape}: {err:?}");
    }
    // A link that stays inside the root is harmless.
    storage
        .local_file(&root, &RelativeMediaPath::new("inner-link.jpg").unwrap())
        .await
        .unwrap();

    let missing = storage
        .local_file(&root, &RelativeMediaPath::new("nope.jpg").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(missing, AppError::NotFound(_)));
    let folder = storage
        .local_file(&root, &RelativeMediaPath::new("in").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(folder, AppError::InvalidInput(_)));
}

/// Unix only for now: Windows symlinks need extra privileges; see the platform matrix.
#[cfg(unix)]
#[tokio::test]
async fn availability_follows_the_folder_and_detects_a_swapped_root() {
    let parent = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let folder = parent.path().join("photos");
    fs::create_dir(&folder).unwrap();
    let storage = FilesystemStorage::new();
    let root = root_for(&folder);
    storage.check_available(&root).await.unwrap();

    // The registered folder is replaced by a symlink to another place.
    fs::remove_dir(&folder).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), &folder).unwrap();
    assert!(matches!(
        storage.check_available(&root).await,
        Err(AppError::Unavailable(_))
    ));

    fs::remove_file(&folder).unwrap();
    assert!(matches!(
        storage.check_available(&root).await,
        Err(AppError::Unavailable(_))
    ));
    let (tx, _rx) = tokio::sync::mpsc::channel(1);
    assert!(matches!(
        storage.scan(&root, tx, CancellationToken::new()).await,
        Err(AppError::Unavailable(_))
    ));
}

#[tokio::test]
async fn resolve_folder_validates_input() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "file.jpg", b"x");
    let storage = FilesystemStorage::new();
    let canonical = dunce::canonicalize(dir.path()).unwrap();
    let with_dots = canonical.join(".").join("sub").join("..").display().to_string();
    fs::create_dir(dir.path().join("sub")).unwrap();
    assert_eq!(storage.resolve_folder(&with_dots).await.unwrap(), canonical);

    assert!(matches!(
        storage.resolve_folder("").await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        storage.resolve_folder("relative/path").await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        storage.resolve_folder("/").await,
        Err(AppError::InvalidInput(_))
    ));
    let file = format!("{}/file.jpg", canonical.display());
    assert!(matches!(
        storage.resolve_folder(&file).await,
        Err(AppError::InvalidInput(_))
    ));
    let missing = format!("{}/missing", canonical.display());
    assert!(matches!(
        storage.resolve_folder(&missing).await,
        Err(AppError::NotFound(_))
    ));
}

#[tokio::test]
async fn cancellation_stops_the_walk() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..200 {
        write(dir.path(), &format!("{n:03}.jpg"), b"x");
    }
    let storage = FilesystemStorage::new();
    let cancel = CancellationToken::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let walker = {
        let storage = storage.clone();
        let root = root_for(dir.path());
        let cancel = cancel.clone();
        tokio::spawn(async move { storage.scan(&root, tx, cancel).await })
    };
    assert!(rx.recv().await.is_some());
    cancel.cancel();
    let mut rest = 0;
    while rx.recv().await.is_some() {
        rest += 1;
    }
    walker.await.unwrap().unwrap();
    assert!(rest < 5, "walk continued after cancellation ({rest} more events)");
}

#[test]
fn only_managed_roots_take_new_files_and_nothing_is_deleted() {
    let storage = FilesystemStorage::new();
    let referenced = storage.capabilities(AccessMode::ReadOnly);
    assert!(referenced.read && referenced.list && referenced.local_path_access);
    assert!(!referenced.write && !referenced.delete);
    let managed = storage.capabilities(AccessMode::ReadWrite);
    assert!(managed.write && managed.atomic_rename);
    assert!(
        managed.delete,
        "managed folders delete their own files on request (ADR 0028)"
    );
}

#[tokio::test]
async fn only_the_cataloged_file_of_a_managed_folder_is_deleted() {
    let storage = FilesystemStorage::new();
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "2024/a.jpg", b"photo a");
    write(dir.path(), "2024/b.jpg", b"photo b");
    let mut root = root_for(dir.path());
    let stat = |rel: &str| {
        let meta = fs::metadata(dir.path().join(rel)).unwrap();
        (meta.len(), Some(OffsetDateTime::from(meta.modified().unwrap())))
    };
    let path = |rel: &str| RelativeMediaPath::new(rel).unwrap();

    // Referenced folders: never.
    let (size, mtime) = stat("2024/a.jpg");
    let refused = storage
        .delete_managed_file(&root, &path("2024/a.jpg"), size, mtime)
        .await;
    assert!(matches!(refused, Err(AppError::Forbidden(_))), "{refused:?}");
    assert!(dir.path().join("2024/a.jpg").exists());

    root.access_mode = AccessMode::ReadWrite;
    // Another size or time than cataloged: not the cataloged file, kept.
    let kept = storage
        .delete_managed_file(&root, &path("2024/a.jpg"), size + 1, mtime)
        .await
        .unwrap();
    assert_eq!(kept, FileDeletion::Changed);
    assert!(dir.path().join("2024/a.jpg").exists());
    // The cataloged file is deleted; a second attempt finds it gone.
    assert_eq!(
        storage
            .delete_managed_file(&root, &path("2024/a.jpg"), size, mtime)
            .await
            .unwrap(),
        FileDeletion::Deleted
    );
    assert!(!dir.path().join("2024/a.jpg").exists());
    assert_eq!(
        storage
            .delete_managed_file(&root, &path("2024/a.jpg"), size, mtime)
            .await
            .unwrap(),
        FileDeletion::Gone
    );
    assert_eq!(
        storage
            .delete_managed_file(&root, &path("1999/x.jpg"), 1, None)
            .await
            .unwrap(),
        FileDeletion::Gone
    );

    // A link in place of the file is not followed: its target stays.
    #[cfg(unix)]
    {
        let (size_b, mtime_b) = stat("2024/b.jpg");
        std::os::unix::fs::symlink(dir.path().join("2024/b.jpg"), dir.path().join("2024/link.jpg")).unwrap();
        let link = storage
            .delete_managed_file(&root, &path("2024/link.jpg"), size_b, mtime_b)
            .await
            .unwrap();
        assert_eq!(link, FileDeletion::Changed);
        assert!(dir.path().join("2024/b.jpg").exists());
        assert!(fs::symlink_metadata(dir.path().join("2024/link.jpg")).is_ok());
    }
}

#[tokio::test]
async fn a_managed_folder_knows_its_identity() {
    let storage = FilesystemStorage::new();
    let parent = tempfile::tempdir().unwrap();
    let folder = dunce::canonicalize(parent.path()).unwrap().join("Library");
    let mut root = root_for(parent.path());
    root.location = folder.to_str().unwrap().to_owned();
    root.access_mode = AccessMode::ReadWrite;
    storage.prepare_managed_folder(&folder, root.id).await.unwrap();
    assert_eq!(storage.root_marker(&root).await.unwrap(), RootMarker::Matches);

    // Another root's marker: another folder or drive is mounted here.
    let other = StorageRoot {
        id: StorageRootId::new(),
        ..root.clone()
    };
    assert_eq!(
        storage.root_marker(&other).await.unwrap(),
        RootMarker::Other(root.id.to_string())
    );

    // Set up before markers existed: the work area is there, the marker is not.
    fs::remove_file(folder.join(".imgstow/root-id")).unwrap();
    assert_eq!(storage.root_marker(&root).await.unwrap(), RootMarker::Unmarked);
    storage.write_root_marker(&root).await.unwrap();
    assert_eq!(storage.root_marker(&root).await.unwrap(), RootMarker::Matches);

    // An empty mount point: no work area, and staging does not create one.
    fs::remove_dir_all(folder.join(".imgstow")).unwrap();
    assert_eq!(storage.root_marker(&root).await.unwrap(), RootMarker::Missing);
    assert!(storage.write_root_marker(&root).await.is_err());
    let source_dir = tempfile::tempdir().unwrap();
    write(source_dir.path(), "a.jpg", b"photo");
    let source = root_for(source_dir.path());
    let staged = storage
        .stage_copy(&source, &RelativeMediaPath::new("a.jpg").unwrap(), &root, "0123-abcd")
        .await;
    assert!(matches!(staged, Err(AppError::Unavailable(_))), "{staged:?}");
    assert!(
        !folder.join(".imgstow").exists(),
        "nothing was written into the empty folder"
    );
}

/// `IMGSTOW_TEST_NETWORK_DIR` names a writable folder on a mounted network
/// share (CI on macOS and Windows).
#[tokio::test]
async fn a_network_share_tells_its_free_space() {
    let Some(share) = std::env::var_os("IMGSTOW_TEST_NETWORK_DIR") else {
        eprintln!("skipped: IMGSTOW_TEST_NETWORK_DIR is not set");
        return;
    };
    // As given (a drive letter on Windows) and as folders are registered (UNC).
    let share = Path::new(&share);
    for dir in [share.to_path_buf(), dunce::canonicalize(share).unwrap()] {
        let free = FilesystemStorage::new().free_space(&dir).await.unwrap();
        eprintln!("{}: {free:?} bytes free", dir.display());
        assert!(free.unwrap() > 0);
    }
}

#[tokio::test]
async fn free_space_and_write_probe() {
    let storage = FilesystemStorage::new();
    let dir = tempfile::tempdir().unwrap();
    assert!(storage.free_space(dir.path()).await.unwrap().unwrap() > 0);
    storage.probe_writable(dir.path()).await.unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "the probe is removed");
    assert!(storage.probe_writable(&dir.path().join("missing")).await.is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
        // Root ignores permissions; the check only means something for other users.
        let writable_anyway = fs::write(locked.join("x"), b"x").is_ok();
        if !writable_anyway {
            assert!(storage.probe_writable(&locked).await.is_err());
        }
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

/// Windows (T-11): junctions need no privilege, so anyone who can write into
/// a folder can make one. A junction is neither walked into nor a way out of
/// the root; one that stays inside it is harmless.
#[cfg(windows)]
#[tokio::test]
async fn junctions_neither_lead_out_of_the_root_nor_are_walked() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let base = dir.path();
    write(base, "in/photo.jpg", b"x");
    write(outside.path(), "escape.jpg", b"outside");
    let junction = |link: &Path, target: &Path| {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J {link:?} {target:?}");
    };
    junction(&base.join("out"), outside.path());
    junction(&base.join("loop"), base);
    junction(&base.join("inner"), &base.join("in"));

    let storage = FilesystemStorage::new();
    let root = root_for(base);
    let (files, problems, _) = collect(&storage, &root).await;
    assert_eq!(files, ["in/photo.jpg"], "junctions are not walked");
    assert!(problems.is_empty(), "{problems:?}");

    let err = storage
        .local_file(&root, &RelativeMediaPath::new("out/escape.jpg").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)), "{err:?}");
    let err = storage
        .sha256(&root, &RelativeMediaPath::new("out/escape.jpg").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)), "{err:?}");
    storage
        .local_file(&root, &RelativeMediaPath::new("inner/photo.jpg").unwrap())
        .await
        .unwrap();

    // The registered folder replaced by a junction to another place.
    let parent = tempfile::tempdir().unwrap();
    let folder = parent.path().join("photos");
    fs::create_dir(&folder).unwrap();
    let swapped = root_for(&folder);
    storage.check_available(&swapped).await.unwrap();
    fs::remove_dir(&folder).unwrap();
    junction(&folder, outside.path());
    assert!(matches!(
        storage.check_available(&swapped).await,
        Err(AppError::Unavailable(_))
    ));
}
