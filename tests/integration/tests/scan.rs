//! End-to-end scan behaviour with the real SQLite catalog and file system
//! provider. Metadata and thumbnails use simple stand-ins; their adapters have
//! their own tests.

use async_trait::async_trait;
use imgstow_application::model::{ExtractedMetadata, Job, PageStart, TimelineFilter, ToolStatus};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{Availability, JobStatus, LibraryId, MediaFormat, Presence, StorageRootId};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct NoMetadata;

#[async_trait]
impl MetadataReader for NoMetadata {
    async fn read(&self, _file: &Path, _format: MediaFormat) -> AppResult<ExtractedMetadata> {
        Ok(ExtractedMetadata::default())
    }
}

struct StubRenderer;

#[async_trait]
impl ThumbnailRenderer for StubRenderer {
    fn generator(&self) -> String {
        "stub 1".into()
    }
    async fn render(&self, _file: &Path, _format: MediaFormat, _edge: u32, output: &Path) -> AppResult<()> {
        tokio::fs::write(output, b"thumb")
            .await
            .map_err(imgstow_application::AppError::internal)
    }
    async fn tools(&self) -> Vec<ToolStatus> {
        Vec::new()
    }
}

struct Env {
    _data: tempfile::TempDir,
    media_parent: tempfile::TempDir,
    app: App,
    library: LibraryId,
    root: StorageRootId,
}

impl Env {
    fn media(&self) -> PathBuf {
        self.media_parent.path().join("photos")
    }
}

async fn env(files: &[&str]) -> Env {
    let data = tempfile::tempdir().unwrap();
    let media_parent = tempfile::tempdir().unwrap();
    let media = media_parent.path().join("photos");
    for (n, f) in files.iter().enumerate() {
        write(&media, f, format!("content {n}").as_bytes());
    }
    fs::create_dir_all(&media).unwrap();
    let catalog = SqliteCatalog::open(&data.path().join("db")).await.unwrap();
    let app = App::new(
        Arc::new(catalog),
        Arc::new(FilesystemStorage::new()),
        Arc::new(NoMetadata),
        Arc::new(StubRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
        },
    );
    let library = app.create_library("Test").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.to_str().unwrap())
        .await
        .unwrap()
        .id;
    Env {
        _data: data,
        media_parent,
        app,
        library,
        root,
    }
}

fn write(base: &Path, rel: &str, content: &[u8]) {
    let path = base.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Snapshot of every file below `dir`: path -> (bytes, mtime).
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let meta = fs::symlink_metadata(e.path()).unwrap();
            if meta.is_dir() {
                stack.push(e.path());
            } else if meta.is_file() {
                out.insert(e.path(), (fs::read(e.path()).unwrap(), meta.modified().unwrap()));
            }
        }
    }
    out
}

async fn scan(env: &Env) -> Job {
    let job = env.app.start_scan(env.root).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = env.app.get_job(job.id).await.unwrap();
        if current.status.is_terminal() {
            return current;
        }
        assert!(Instant::now() < deadline, "scan did not finish: {current:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn presences(env: &Env) -> Vec<(String, Presence)> {
    let page = env
        .app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 500)
        .await
        .unwrap();
    let mut out = Vec::new();
    for item in page.items {
        let detail = env.app.get_asset(item.id).await.unwrap();
        for l in detail.locations {
            out.push((l.relative_path, l.presence));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[tokio::test]
async fn scan_is_idempotent_and_never_touches_originals() {
    let env = env(&["a.jpg", "2023/b.png", "2023/trip/c.mov", "notes.txt"]).await;
    let before = snapshot(&env.media());

    let first = scan(&env).await;
    assert_eq!(first.status, JobStatus::Succeeded, "{first:?}");
    assert_eq!((first.discovered, first.added, first.error_count), (3, 3, 0));

    let second = scan(&env).await;
    assert_eq!(second.status, JobStatus::Succeeded);
    assert_eq!(
        (second.added, second.updated, second.unchanged, second.missing),
        (0, 0, 3, 0)
    );
    assert_eq!(
        env.app
            .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 100)
            .await
            .unwrap()
            .total
            .unwrap(),
        3
    );

    assert_eq!(
        snapshot(&env.media()),
        before,
        "originals (bytes and mtimes) are unchanged"
    );
}

#[tokio::test]
async fn deleted_and_changed_files_are_reconciled_without_losing_identity() {
    let env = env(&["keep.jpg", "gone.jpg", "edit.jpg"]).await;
    scan(&env).await;
    let ids_before: Vec<_> = env
        .app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 100)
        .await
        .unwrap()
        .items
        .iter()
        .map(|a| a.id)
        .collect();

    fs::remove_file(env.media().join("gone.jpg")).unwrap();
    fs::write(env.media().join("edit.jpg"), b"edited elsewhere, longer content").unwrap();
    let job = scan(&env).await;
    assert_eq!(
        (job.added, job.updated, job.unchanged, job.missing),
        (0, 1, 1, 1),
        "{job:?}"
    );

    let ids_after: Vec<_> = env
        .app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 100)
        .await
        .unwrap()
        .items
        .iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(ids_before.len(), ids_after.len(), "nothing is deleted from the catalog");
    assert_eq!(
        presences(&env).await,
        [
            ("edit.jpg".to_owned(), Presence::Present),
            ("gone.jpg".to_owned(), Presence::Missing),
            ("keep.jpg".to_owned(), Presence::Present)
        ]
    );

    // The file comes back: present again, same asset.
    fs::write(env.media().join("gone.jpg"), b"content 1").unwrap();
    let job = scan(&env).await;
    assert_eq!(job.added, 0);
    assert!(presences(&env).await.iter().all(|(_, p)| *p == Presence::Present));
}

#[tokio::test]
async fn an_empty_walk_never_marks_everything_missing() {
    // Simulates an unmounted mount point: the folder still exists but is empty.
    let env = env(&["a.jpg", "b.jpg"]).await;
    scan(&env).await;
    let parked = env.media_parent.path().join("parked");
    fs::create_dir(&parked).unwrap();
    for f in ["a.jpg", "b.jpg"] {
        fs::rename(env.media().join(f), parked.join(f)).unwrap();
    }
    let job = scan(&env).await;
    assert_eq!(job.missing, 0, "{job:?}");
    assert!(
        job.message
            .as_deref()
            .unwrap_or_default()
            .contains("no media files were found")
    );
    assert!(presences(&env).await.iter().all(|(_, p)| *p == Presence::Present));
}

#[tokio::test]
async fn an_unreachable_folder_fails_the_scan_and_changes_nothing() {
    let env = env(&["a.jpg"]).await;
    scan(&env).await;
    fs::rename(env.media(), env.media_parent.path().join("unplugged")).unwrap();

    let job = scan(&env).await;
    assert_eq!(job.status, JobStatus::Failed);
    let roots = env.app.list_storage_roots(env.library).await.unwrap();
    assert_eq!(roots[0].availability, Availability::Offline);
    assert_eq!(presences(&env).await, [("a.jpg".to_owned(), Presence::Present)]);
    let page = env
        .app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap();
    assert!(
        !page.items[0].available,
        "offline originals are shown as unavailable, not deleted"
    );
}

/// Unix only: Windows file names are UTF-16 and cannot hold these bytes.
#[cfg(unix)]
#[tokio::test]
async fn unrepresentable_names_warn_but_do_not_block_reconciliation() {
    use std::os::unix::ffi::OsStrExt;
    let env = env(&["a.jpg", "b.jpg"]).await;
    scan(&env).await;
    let bad = env.media().join(std::ffi::OsStr::from_bytes(b"bad\xff.jpg"));
    if let Err(err) = fs::write(&bad, b"x") {
        // APFS and other Unicode-only file systems refuse such names (EILSEQ), so the
        // case cannot occur there.
        eprintln!("skipped: the file system refuses non-UTF-8 names ({err})");
        return;
    }
    fs::remove_file(env.media().join("b.jpg")).unwrap();

    let job = scan(&env).await;
    assert_eq!((job.warning_count, job.error_count, job.missing), (1, 0, 1), "{job:?}");
    let issues = env.app.job_issues(job.id, 10).await.unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, imgstow_application::model::IssueSeverity::Warning);
}

/// Counts metadata reads; reports no capture time, so the file time is used.
struct CountingMetadata(std::sync::atomic::AtomicUsize);

#[async_trait]
impl MetadataReader for CountingMetadata {
    async fn read(&self, _file: &Path, _format: MediaFormat) -> AppResult<ExtractedMetadata> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(ExtractedMetadata::default())
    }
}

#[tokio::test]
async fn outdated_metadata_is_read_again_without_counting_as_a_change() {
    use imgstow_application::ports::CatalogRepository;
    use imgstow_domain::RelativeMediaPath;
    use std::sync::atomic::Ordering;

    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    write(media.path(), "a.jpg", b"one");
    write(media.path(), "sub/b.jpg", b"two");
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let metadata = Arc::new(CountingMetadata(Default::default()));
    let app = App::new(
        catalog.clone(),
        Arc::new(FilesystemStorage::new()),
        metadata.clone(),
        Arc::new(StubRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 1,
            scan_concurrency: 4,
        },
    );
    let library = app.create_library("T").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.path().to_str().unwrap())
        .await
        .unwrap()
        .id;
    let env_scan = |app: App| async move {
        let job = app.start_scan(root).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let job = app.get_job(job.id).await.unwrap();
            if job.status.is_terminal() {
                return job;
            }
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };

    let first = env_scan(app.clone()).await;
    assert_eq!((first.added, metadata.0.load(Ordering::SeqCst)), (2, 2));

    // File times are shown in the local time zone of that instant, not UTC.
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap();
    for item in &page.items {
        let detail = app.get_asset(item.id).await.unwrap();
        let file = media.path().join(&detail.locations[0].relative_path);
        let mtime = time::OffsetDateTime::from(fs::metadata(file).unwrap().modified().unwrap());
        let local = imgstow_application::localtime::to_local(mtime);
        let expected =
            imgstow_domain::CaptureTime::from_instant(local, imgstow_domain::CaptureTimeSource::FileModified);
        assert_eq!(item.capture_offset, expected.offset_string());
        assert_eq!(item.capture_local, expected.local_string());
    }

    // Unchanged files with current metadata are not read again.
    let second = env_scan(app.clone()).await;
    assert_eq!((second.unchanged, metadata.0.load(Ordering::SeqCst)), (2, 2));

    // Simulate metadata written by an older extractor version.
    let path = RelativeMediaPath::new("sub/b.jpg").unwrap();
    let known = catalog.find_location(root, &path).await.unwrap().unwrap();
    let capture = imgstow_domain::CaptureTime::from_utc(
        time::OffsetDateTime::UNIX_EPOCH,
        imgstow_domain::CaptureTimeSource::FileModified,
    );
    catalog
        .update_location_content(
            known.id,
            known.asset_id,
            MediaFormat::Jpeg,
            &ExtractedMetadata::default(),
            &capture,
            known.size_bytes,
            known.modified_at,
            &known.content_sha256,
            second.id,
            0,
        )
        .await
        .unwrap();

    let third = env_scan(app.clone()).await;
    assert_eq!(
        metadata.0.load(Ordering::SeqCst),
        3,
        "only the outdated file is read again"
    );
    assert_eq!((third.updated, third.unchanged, third.added), (0, 2, 0));
    let refreshed = catalog.find_location(root, &path).await.unwrap().unwrap();
    assert_eq!(refreshed.asset_id, known.asset_id, "identity is kept");
    assert!(refreshed.metadata_version >= 1);
    let detail = app.get_asset(known.asset_id).await.unwrap();
    assert_ne!(
        detail.summary.capture_local, "1970-01-01T00:00:00",
        "metadata was refreshed"
    );

    // The folder view and tree see the real structure.
    let tree = app.folder_tree(root).await.unwrap();
    let view: Vec<(&str, u64, u64)> = tree
        .iter()
        .map(|n| (n.path.as_str(), n.media_count, n.total_count))
        .collect();
    assert_eq!(view, vec![("", 1, 2), ("sub", 1, 1)]);
}

/// Concurrent processing must not hide collisions between new files whose names
/// differ only by letter case (checked and inserted under one lock).
#[tokio::test]
async fn concurrent_scan_reports_every_case_collision() {
    let mut names: Vec<String> = (0..40).map(|i| format!("plain/{i:02}.jpg")).collect();
    for i in 0..10 {
        names.push(format!("pairs/Photo{i}.jpg"));
        names.push(format!("pairs/photo{i}.jpg"));
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let env = env(&refs).await;
    if fs::read_dir(env.media().join("pairs")).unwrap().count() < 20 {
        eprintln!("skipped: the file system is case-insensitive");
        return;
    }
    let job = scan(&env).await;
    assert_eq!((job.added, job.error_count), (60, 0), "{job:?}");
    let issues = env.app.job_issues(job.id, 100).await.unwrap();
    let collisions = issues.iter().filter(|i| i.message.contains("collide")).count();
    assert_eq!(collisions, 10, "{issues:?}");
}
