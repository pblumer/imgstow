//! End-to-end scan behaviour with the real SQLite catalog and file system
//! provider. Metadata and thumbnails use simple stand-ins; their adapters have
//! their own tests.

use async_trait::async_trait;
use imgstow_application::model::{ExtractedMetadata, Job, PageStart, TimelineFilter, ToolStatus};
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppResult, FolderPolicy};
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
    env_with(files, Arc::new(NoMetadata)).await
}

/// Reads metadata slowly, so that a scan can be paused while it runs.
struct SlowMetadata;

#[async_trait]
impl MetadataReader for SlowMetadata {
    async fn read(&self, _file: &Path, _format: MediaFormat) -> AppResult<ExtractedMetadata> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(ExtractedMetadata::default())
    }
}

async fn env_with(files: &[&str], metadata: Arc<dyn MetadataReader>) -> Env {
    let data = tempfile::tempdir().unwrap();
    let media_parent = tempfile::tempdir().unwrap();
    let media = media_parent.path().join("photos");
    for (n, f) in files.iter().enumerate() {
        write(&media, f, format!("content {n}").as_bytes());
    }
    fs::create_dir_all(&media).unwrap();
    let catalog = imgstow_catalog::testing::open(&data.path().join("db")).await;
    let app = App::new(
        catalog,
        Arc::new(FilesystemStorage::new()),
        metadata,
        Arc::new(StubRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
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
    wait(env, job.id).await
}

async fn wait(env: &Env, job: imgstow_domain::JobId) -> Job {
    let job = env.app.get_job(job).await.unwrap();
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
    use imgstow_domain::RelativeMediaPath;
    use std::sync::atomic::Ordering;

    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    write(media.path(), "a.jpg", b"one");
    write(media.path(), "sub/b.jpg", b"two");
    let catalog = imgstow_catalog::testing::open(&data.path().join("db")).await;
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
            cache_budget_bytes: 0,
            upload_dir: None,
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
            None,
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

/// Bit-identical files are grouped; nothing is removed without a decision; a
/// decision keeps one medium, merges the organisation of the others into it
/// and moves them to the trash (files untouched); stale decisions change nothing.
#[tokio::test]
async fn duplicates_are_grouped_and_resolved_only_by_decision() {
    use imgstow_application::model::{AlbumKind, AssetChanges, AssetVersion, DuplicateDecision};
    use imgstow_domain::TagPath;

    let env = env(&[]).await;
    let media = env.media();
    write(&media, "2024/a.jpg", b"same bytes");
    write(&media, "2024/b.jpg", b"other bytes");
    write(&media, "2024/single.jpg", b"unique");
    scan(&env).await;
    assert_eq!(env.app.duplicate_summary(env.library).await.unwrap().groups, 0);
    // Copies turn up later (here at shorter paths): the originals are still suggested.
    write(&media, "c/a.jpg", b"same bytes");
    write(&media, "c/a2.jpg", b"same bytes");
    write(&media, "c/b.jpg", b"other bytes");
    let before = snapshot(&media);
    scan(&env).await;

    let summary = env.app.duplicate_summary(env.library).await.unwrap();
    assert_eq!((summary.groups, summary.extra, summary.ignored), (2, 3, 0));
    assert_eq!(summary.extra_bytes, 2 * 10 + 11);
    // Largest files first, paged.
    let first = env
        .app
        .duplicate_groups(env.library, None, Some(1), false)
        .await
        .unwrap();
    assert_eq!(first.groups.len(), 1);
    assert_eq!(first.groups[0].size_bytes, 11);
    let second = env
        .app
        .duplicate_groups(env.library, first.next_cursor.as_deref(), Some(1), false)
        .await
        .unwrap();
    assert!(second.next_cursor.is_none());
    let (b, a) = (&first.groups[0], &second.groups[0]);
    assert_eq!((a.assets.len(), b.assets.len()), (3, 2));
    let path = |g: &imgstow_application::model::DuplicateGroup, id| {
        g.assets.iter().find(|d| d.summary.id == id).unwrap().locations[0]
            .relative_path
            .clone()
    };
    // Without organisation the medium cataloged first is suggested.
    assert_eq!(path(a, a.suggested), "2024/a.jpg");
    assert_eq!(path(b, b.suggested), "2024/b.jpg");

    // Organise the copies; the decision keeps the original and merges.
    let id_of = |p: &str| {
        a.assets
            .iter()
            .find(|d| d.locations[0].relative_path == p)
            .unwrap()
            .summary
            .id
    };
    let (keep, copy, copy2) = (id_of("2024/a.jpg"), id_of("c/a.jpg"), id_of("c/a2.jpg"));
    let detail = env.app.get_asset(copy).await.unwrap();
    env.app
        .update_assets(
            env.library,
            vec![AssetVersion {
                id: copy,
                revision: detail.summary.revision,
            }],
            AssetChanges {
                rating: Some(4),
                favorite: Some(true),
                add_tags: vec![TagPath::new("Reisen/Rom").unwrap()],
                ..AssetChanges::default()
            },
        )
        .await
        .unwrap();
    let album = env
        .app
        .create_album(env.library, None, AlbumKind::Album, "Rom")
        .await
        .unwrap();
    env.app.change_album_items(album.id, vec![copy2], vec![]).await.unwrap();
    // Now the organised copy is suggested; the user decides otherwise.
    let groups = env.app.duplicate_groups(env.library, None, None, false).await.unwrap();
    let a = groups.groups.iter().find(|g| g.size_bytes == 10).unwrap();
    assert_eq!(a.suggested, copy);

    // Invalid decisions are refused before anything changes.
    let decide = |keep, trash: Vec<_>| DuplicateDecision {
        sha256: a.sha256.clone(),
        keep,
        trash,
    };
    for bad in [
        decide(keep, vec![]),
        decide(keep, vec![keep]),
        decide(keep, vec![copy, copy]),
    ] {
        assert!(env.app.resolve_duplicates(env.library, vec![bad], true).await.is_err());
    }
    // A decision naming a medium of another group is stale and changes nothing.
    let foreign = b.assets[0].summary.id;
    let stale = env
        .app
        .resolve_duplicates(env.library, vec![decide(keep, vec![foreign])], true)
        .await
        .unwrap();
    assert_eq!((stale.resolved, stale.trashed, stale.stale.len()), (0, 0, 1));

    let done = env
        .app
        .resolve_duplicates(env.library, vec![decide(keep, vec![copy, copy2])], true)
        .await
        .unwrap();
    assert_eq!((done.resolved, done.trashed), (1, 2));
    let kept = env.app.get_asset(keep).await.unwrap();
    assert_eq!((kept.summary.rating, kept.summary.favorite), (4, true));
    assert_eq!(kept.tags, vec!["Reisen/Rom".to_owned()]);
    assert_eq!(kept.albums, vec![album.id]);
    assert!(env.app.get_asset(copy).await.unwrap().summary.trashed_at.is_some());
    // Deciding again on the same group is stale (the copies are in the trash).
    let again = env
        .app
        .resolve_duplicates(env.library, vec![decide(keep, vec![copy])], true)
        .await
        .unwrap();
    assert_eq!(again.stale.len(), 1);

    // The other group is intended: ignored, then shown again.
    env.app
        .set_duplicate_ignored(env.library, &b.sha256, true)
        .await
        .unwrap();
    let summary = env.app.duplicate_summary(env.library).await.unwrap();
    assert_eq!((summary.groups, summary.extra, summary.ignored), (0, 0, 1));
    let ignored = env.app.duplicate_groups(env.library, None, None, true).await.unwrap();
    assert_eq!(ignored.groups.len(), 1);
    assert!(ignored.groups[0].ignored);
    env.app
        .set_duplicate_ignored(env.library, &b.sha256, false)
        .await
        .unwrap();
    assert_eq!(env.app.duplicate_summary(env.library).await.unwrap().groups, 1);

    // Restoring a copy brings its group back; files never changed.
    env.app.restore_assets(env.library, vec![copy]).await.unwrap();
    assert_eq!(env.app.duplicate_summary(env.library).await.unwrap().groups, 2);
    assert!(env.app.set_duplicate_ignored(env.library, "nope", true).await.is_err());
    assert!(
        env.app
            .duplicate_groups(env.library, Some("garbage"), None, false)
            .await
            .is_err()
    );
    assert_eq!(snapshot(&media), before);
}

#[tokio::test]
async fn a_paused_scan_resumes_where_it_stopped() {
    let files: Vec<String> = (0..40).map(|n| format!("f{n:02}.jpg")).collect();
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    let env = env_with(&names, Arc::new(SlowMetadata)).await;
    let job = env.app.start_scan(env.root).await.unwrap();
    // Wait until some files are cataloged, then pause.
    let deadline = Instant::now() + Duration::from_secs(20);
    while env.app.get_job(job.id).await.unwrap().added == 0 {
        assert!(Instant::now() < deadline, "scan made no progress");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    env.app.pause_job(job.id).await.unwrap();
    let paused = wait(&env, job.id).await;
    assert_eq!(paused.status, JobStatus::Paused, "{paused:?}");
    assert!(
        paused.added < 40,
        "the pause came too late to test anything: {paused:?}"
    );
    assert!(paused.message.unwrap().contains("resume"));
    // A paused scan marks nothing missing.
    assert!(presences(&env).await.iter().all(|(_, p)| *p == Presence::Present));

    // Pausing again or resuming twice is refused.
    assert!(env.app.pause_job(job.id).await.is_err());
    let resumed = env.app.resume_scan(job.id).await.unwrap();
    assert_eq!(resumed.id, job.id, "resuming continues the same job");
    assert!(env.app.resume_scan(job.id).await.is_err());
    let done = wait(&env, job.id).await;
    assert_eq!(done.status, JobStatus::Succeeded, "{done:?}");
    assert_eq!(done.added, 40, "every file is added exactly once: {done:?}");
    assert_eq!(
        done.unchanged, 0,
        "files seen before the pause are not counted again: {done:?}"
    );
    assert_eq!(presences(&env).await.len(), 40);

    // A completed scan cannot be resumed; a new scan finds nothing new.
    assert!(env.app.resume_scan(job.id).await.is_err());
    let again = scan(&env).await;
    assert_eq!((again.added, again.unchanged), (0, 40));
}

#[tokio::test]
async fn a_new_scan_replaces_a_paused_one() {
    let files: Vec<String> = (0..16).map(|n| format!("f{n:02}.jpg")).collect();
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    let env = env_with(&names, Arc::new(SlowMetadata)).await;
    let first = env.app.start_scan(env.root).await.unwrap();
    env.app.pause_job(first.id).await.unwrap();
    assert_eq!(wait(&env, first.id).await.status, JobStatus::Paused);
    let second = scan(&env).await;
    assert_eq!(second.status, JobStatus::Succeeded);
    let first = env.app.get_job(first.id).await.unwrap();
    assert_eq!(first.status, JobStatus::Cancelled, "{first:?}");
    assert!(env.app.resume_scan(first.id).await.is_err());
}

#[tokio::test]
async fn filter_rules_choose_what_is_cataloged_and_never_mark_left_out_files_missing() {
    let env = env(&[
        "a.jpg",
        "b.png",
        "2024/c.jpg",
        "2024/tmp/d.jpg",
        "Private/e.jpg",
        "Private/deep/f.jpg",
    ])
    .await;
    let first = scan(&env).await;
    assert_eq!(first.added, 6);

    let filter = imgstow_domain::ScanFilter {
        include: vec!["*.jpg".into()],
        exclude: vec![" Private ".into(), "**/tmp/**".into()],
    };
    let root = env.app.set_scan_filter(env.root, filter).await.unwrap();
    assert_eq!(
        root.scan_filter.exclude,
        vec!["Private".to_owned(), "**/tmp/**".to_owned()]
    );
    // New files below left-out folders are not cataloged.
    write(&env.media(), "Private/g.jpg", b"new");
    write(&env.media(), "h.png", b"new");
    write(&env.media(), "2024/i.jpg", b"new");
    let filtered = scan(&env).await;
    assert_eq!(filtered.status, JobStatus::Succeeded);
    assert_eq!(filtered.added, 1, "only 2024/i.jpg is new and accepted: {filtered:?}");
    assert_eq!(filtered.missing, 0, "left-out files are not gone: {filtered:?}");
    let all = presences(&env).await;
    assert_eq!(all.len(), 7);
    assert!(all.iter().all(|(_, p)| *p == Presence::Present), "{all:?}");

    // A really deleted accepted file is still noticed.
    fs::remove_file(env.media().join("a.jpg")).unwrap();
    let after_delete = scan(&env).await;
    assert_eq!(after_delete.missing, 1);

    // Clearing the rules brings the left-out files in.
    env.app
        .set_scan_filter(env.root, imgstow_domain::ScanFilter::default())
        .await
        .unwrap();
    let cleared = scan(&env).await;
    assert_eq!(cleared.added, 2, "Private/g.jpg and h.png: {cleared:?}");

    // Invalid patterns are refused.
    let bad = imgstow_domain::ScanFilter {
        include: Vec::new(),
        exclude: vec!["../x".into()],
    };
    assert!(env.app.set_scan_filter(env.root, bad).await.is_err());
}

#[tokio::test]
async fn due_folders_are_rescanned_automatically() {
    let env = env(&["a.jpg"]).await;
    let now = time::OffsetDateTime::now_utc();
    // Without an interval nothing happens.
    assert!(env.app.start_due_scans(now).await.unwrap().is_empty());
    // Out of range is refused.
    assert!(env.app.set_auto_scan(env.root, Some(4)).await.is_err());
    assert!(env.app.set_auto_scan(env.root, Some(10_081)).await.is_err());
    let root = env.app.set_auto_scan(env.root, Some(15)).await.unwrap();
    assert_eq!(root.auto_scan_minutes, Some(15));

    // Never scanned: due at once.
    let started = env.app.start_due_scans(now).await.unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(wait(&env, started[0].id).await.status, JobStatus::Succeeded);
    // Scanned just now: not due; due once the interval has passed.
    assert!(env.app.start_due_scans(now).await.unwrap().is_empty());
    let later = time::OffsetDateTime::now_utc() + time::Duration::minutes(16);
    write(&env.media(), "b.jpg", b"new");
    let started = env.app.start_due_scans(later).await.unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(wait(&env, started[0].id).await.added, 1);

    // A paused scan is left alone.
    let paused = env.app.start_scan(env.root).await.unwrap();
    if env.app.pause_job(paused.id).await.is_ok() && wait(&env, paused.id).await.status == JobStatus::Paused {
        let much_later = later + time::Duration::hours(2);
        assert!(env.app.start_due_scans(much_later).await.unwrap().is_empty());
    }

    // Switched off again: nothing is started.
    env.app.set_auto_scan(env.root, None).await.unwrap();
    let much_later = later + time::Duration::days(30);
    assert!(env.app.start_due_scans(much_later).await.unwrap().is_empty());
}

#[tokio::test]
async fn watched_folders_are_rescanned_after_changes() {
    let env = env(&["a.jpg"]).await;
    let first = env.app.start_scan(env.root).await.unwrap();
    wait(&env, first.id).await;
    env.app.set_auto_scan(env.root, Some(1440)).await.unwrap();
    let stop = tokio_util::sync::CancellationToken::new();
    env.app
        .spawn_watchers(stop.clone(), std::time::Duration::from_millis(300));

    // The watcher picks the folder up at once and reacts to a new file.
    let scans = || async {
        env.app
            .list_jobs(env.library, 50)
            .await
            .unwrap()
            .into_iter()
            .filter(|j| j.kind == imgstow_application::model::JobKind::Scan)
            .collect::<Vec<_>>()
    };
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    write(&env.media(), "nested/b.jpg", b"new photo");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let rescan = loop {
        let jobs = scans().await;
        if let Some(job) = jobs.iter().find(|j| j.id != first.id && j.status.is_terminal()) {
            break job.clone();
        }
        assert!(std::time::Instant::now() < deadline, "no rescan after the change");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!((rescan.status, rescan.added), (JobStatus::Succeeded, 1));
    stop.cancel();
}

/// A scan counts as paused a moment before its task has ended. Resumed in
/// that moment, it must still be possible to stop it.
#[tokio::test(flavor = "multi_thread")]
async fn a_scan_resumed_at_once_can_still_be_stopped() {
    let files: Vec<String> = (0..40).map(|n| format!("f{n:02}.jpg")).collect();
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    for round in 0..20 {
        let env = env_with(&names, Arc::new(SlowMetadata)).await;
        let job = env.app.start_scan(env.root).await.unwrap();
        env.app.pause_job(job.id).await.unwrap();
        while env.app.get_job(job.id).await.unwrap().status != JobStatus::Paused {
            tokio::task::yield_now().await;
        }
        assert!(env.app.pause_job(job.id).await.is_err(), "round {round}: paused twice");
        env.app.resume_scan(job.id).await.unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        env.app.cancel_job(job.id).await.unwrap();
        let stopped = wait(&env, job.id).await;
        assert_eq!(stopped.status, JobStatus::Cancelled, "round {round}: {stopped:?}");
    }
}

/// Thumbnails from before the conversion to sRGB have wrong colours (ADR 0076).
#[tokio::test]
async fn outdated_thumbnails_are_rendered_again_or_kept_while_the_original_is_away() {
    let env = env(&["a.jpg"]).await;
    scan(&env).await;
    let page = env
        .app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap();
    let asset = page.items[0].id;
    let current = env.app.thumbnail(asset, false).await.unwrap();
    let name = current.file_name().unwrap().to_str().unwrap();
    let outdated = current.with_file_name(name.replace("-c2.jpg", ".jpg"));
    assert_ne!(current, outdated);

    fs::remove_file(&current).unwrap();
    fs::write(&outdated, b"too dark").unwrap();
    assert_eq!(env.app.thumbnail(asset, false).await.unwrap(), current);
    assert!(!outdated.exists(), "replaced");

    fs::remove_file(&current).unwrap();
    fs::write(&outdated, b"too dark").unwrap();
    fs::remove_dir_all(env.media()).unwrap();
    assert_eq!(env.app.thumbnail(asset, false).await.unwrap(), outdated);
}
