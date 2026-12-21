//! S3 storage through the whole application (STO-02, M4 step 1, ADR 0047): a
//! bucket prefix on an S3 server in the test process is cataloged read-only
//! with real metadata, sidecars, thumbnails and video playback; a rescan
//! downloads nothing again, a deleted object becomes missing, and a stopped
//! service makes the root offline without marking anything missing. The
//! objects are only read. Skips with a notice when libvips/FFmpeg are
//! missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{AssetChanges, AssetVersion, ImportLayout, PageStart, SidecarState, TimelineFilter};
use imgstow_application::s3::{S3RootRequest, Secret};
use imgstow_application::storage_router::StorageRouter;
use imgstow_application::{App, AppConfig, AppError, FolderPolicy};
use imgstow_domain::{AccessMode, Availability, CaptureTimeSource, JobId, JobStatus, Presence};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use imgstow_storage_s3::testing::{ACCESS_KEY, SECRET_KEY, TestServer};
use imgstow_storage_s3::{S3Options, S3Storage};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn tools_present() -> bool {
    let ok = ["vipsthumbnail", "vipsheader"].iter().all(|t| {
        std::process::Command::new(t)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }) && ["ffmpeg", "ffprobe"].iter().all(|t| {
        std::process::Command::new(t)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !ok {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "media tools are required but missing"
        );
        eprintln!("skipping: libvips/FFmpeg tools are not installed");
    }
    ok
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/media")
            .join(name),
    )
    .unwrap()
}

async fn wait_job(app: &App, job: JobId) -> imgstow_application::model::Job {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let j = app.get_job(job).await.unwrap();
        if j.status.is_terminal() {
            return j;
        }
        assert!(Instant::now() < deadline, "job did not finish: {j:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_bucket_prefix_is_cataloged_read_only() {
    if !tools_present() {
        return;
    }
    let server = TestServer::start().await;
    server.create_bucket("family").await;
    let objects = [
        ("2024/summer/photo.jpg", fixture("exif-full-rot6.jpg")),
        ("2024/summer/photo.xmp", fixture("sidecar.xmp")),
        ("2024/clip.mp4", fixture("video-rot90.mp4")),
        ("2024/broken.jpg", fixture("truncated.jpg")),
        ("2023/elsewhere.jpg", fixture("exif-south-west.jpg")),
    ];
    for (key, bytes) in &objects {
        server.put("family", key, bytes).await;
    }

    let data = tempfile::tempdir().unwrap();
    let s3 = Arc::new(S3Storage::new(S3Options::new(
        data.path().join("secrets"),
        data.path().join("cache/originals"),
    )));
    let storage = StorageRouter::new(Arc::new(FilesystemStorage::new())).with_s3(s3.clone());
    let app = App::new(
        imgstow_catalog::testing::open(&data.path().join("db")).await,
        Arc::new(storage),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let library = app.create_library("Family").await.unwrap().id;
    let root = app
        .add_s3_root(
            library,
            S3RootRequest {
                display_name: None,
                endpoint: Some(server.endpoint()),
                region: String::new(),
                bucket: "family".into(),
                prefix: "2024".into(),
                path_style: None,
                access_key_id: ACCESS_KEY.into(),
                secret_access_key: Secret::new(SECRET_KEY),
                managed: false,
            },
        )
        .await
        .unwrap();
    // The catalog keeps the connection, never the key.
    let db = std::fs::read(data.path().join("db/catalog.sqlite3")).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&db).contains(SECRET_KEY));

    let scan = app.start_scan(root.id).await.unwrap();
    let job = wait_job(&app, scan.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!(job.added, 3, "only the prefix: {job:?}");
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    let by_name = |name: &str| page.items.iter().find(|a| a.file_name == name).unwrap().id;

    // Metadata and sidecar come from the downloaded original.
    let photo = app.get_asset(by_name("photo.jpg")).await.unwrap();
    assert_eq!(photo.orientation, Some(6));
    assert_ne!(
        photo.summary.capture_source,
        imgstow_domain::CaptureTimeSource::FileModified,
        "the EXIF date is read"
    );
    assert_eq!(photo.title.as_deref(), Some("Title from the sidecar"));
    assert_eq!(photo.locations[0].relative_path, "summer/photo.jpg");
    assert_eq!(photo.locations[0].sidecar_path.as_deref(), Some("summer/photo.xmp"));
    let thumb = app.thumbnail(photo.summary.id, true).await.unwrap();
    assert!(std::fs::metadata(thumb).unwrap().len() > 0);

    // The video plays from the cached original.
    let clip = by_name("clip.mp4");
    let video = app.playable_video(clip).await.unwrap();
    assert_eq!(video.content_type, "video/mp4");
    assert!(video.path.starts_with(data.path().join("cache/originals")));
    assert!(app.thumbnail(by_name("broken.jpg"), true).await.is_err());

    // A rescan downloads nothing again.
    let downloaded = s3.usage().bytes_downloaded.load(Ordering::Relaxed);
    let job = wait_job(&app, app.start_scan(root.id).await.unwrap().id).await;
    assert_eq!((job.status, job.unchanged), (JobStatus::Succeeded, 3), "{job:?}");
    assert_eq!(s3.usage().bytes_downloaded.load(Ordering::Relaxed), downloaded);

    // A deleted object is missing after the next scan.
    server
        .client()
        .delete_object()
        .bucket("family")
        .key("2024/broken.jpg")
        .send()
        .await
        .unwrap();
    let job = wait_job(&app, app.start_scan(root.id).await.unwrap().id).await;
    assert_eq!(job.missing, 1, "{job:?}");
    let broken = app.get_asset(by_name("broken.jpg")).await.unwrap();
    assert_eq!(broken.locations[0].presence, Presence::Missing);

    // A stopped service: the root is offline and nothing else goes missing.
    drop(server);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let refused = app.start_scan(root.id).await;
    match refused {
        Ok(scan) => {
            let job = wait_job(&app, scan.id).await;
            assert_ne!(job.status, JobStatus::Succeeded, "{job:?}");
        }
        Err(e) => assert!(matches!(e, AppError::Unavailable(_)), "{e:?}"),
    }
    let roots = app.list_storage_roots(library).await.unwrap();
    assert_eq!(roots[0].availability, Availability::Offline);
    let photo = app.get_asset(photo.summary.id).await.unwrap();
    assert_eq!(photo.locations[0].presence, Presence::Present);
}

async fn s3_app(data: &std::path::Path) -> (App, Arc<S3Storage>) {
    let s3 = Arc::new(S3Storage::new(S3Options::new(
        data.join("secrets"),
        data.join("cache/originals"),
    )));
    let storage = StorageRouter::new(Arc::new(FilesystemStorage::new())).with_s3(s3.clone());
    let app = App::new(
        imgstow_catalog::testing::open(&data.join("db")).await,
        Arc::new(storage),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    (app, s3)
}

fn managed_request(server: &TestServer, prefix: &str) -> S3RootRequest {
    S3RootRequest {
        display_name: None,
        endpoint: Some(server.endpoint()),
        region: String::new(),
        bucket: "family".into(),
        prefix: prefix.into(),
        path_style: None,
        access_key_id: ACCESS_KEY.into(),
        secret_access_key: Secret::new(SECRET_KEY),
        managed: true,
    }
}

async fn bucket_keys(server: &TestServer, prefix: &str) -> Vec<String> {
    let out = server
        .client()
        .list_objects_v2()
        .bucket("family")
        .prefix(prefix)
        .send()
        .await
        .unwrap();
    let mut keys: Vec<String> = out
        .contents()
        .iter()
        .filter_map(|o| o.key().map(str::to_owned))
        .collect();
    keys.sort();
    keys
}

/// STO-02, ADR 0048: imports copy into managed S3 storage, verified and
/// without downloading their own uploads again; marks go into sidecars in
/// the bucket; purging deletes the object; the source stays untouched.
#[tokio::test]
async fn imports_go_into_managed_s3_storage() {
    if !tools_present() {
        return;
    }
    let server = TestServer::start().await;
    server.create_bucket("family").await;
    server
        .put("family", "shared/theirs.jpg", &fixture("exif-south-west.jpg"))
        .await;
    let data = tempfile::tempdir().unwrap();
    let (app, s3) = s3_app(data.path()).await;
    let library = app.create_library("Family").await.unwrap().id;

    // Managed storage only starts in an empty place.
    let refused = app.add_s3_root(library, managed_request(&server, "shared")).await;
    assert!(matches!(refused, Err(AppError::Conflict(_))), "{refused:?}");
    let root = app
        .add_s3_root(library, managed_request(&server, "library"))
        .await
        .unwrap();
    assert_eq!(root.access_mode, AccessMode::ReadWrite);

    let source = data.path().join("card");
    std::fs::create_dir_all(source.join("DCIM")).unwrap();
    std::fs::write(source.join("DCIM/photo.jpg"), fixture("exif-full-rot6.jpg")).unwrap();
    std::fs::write(source.join("DCIM/clip.mp4"), fixture("video-rot90.mp4")).unwrap();
    let scan_png = source.join("DCIM/scan.png");
    std::fs::write(&scan_png, fixture("no-exif.png")).unwrap();
    let may_2019 = std::time::UNIX_EPOCH + Duration::from_secs(1_556_712_000); // 2019-05-01 12:00 UTC
    std::fs::File::options()
        .write(true)
        .open(&scan_png)
        .unwrap()
        .set_modified(may_2019)
        .unwrap();
    let source_before: Vec<(String, Vec<u8>)> = ["photo.jpg", "clip.mp4", "scan.png"]
        .iter()
        .map(|n| (n.to_string(), std::fs::read(source.join("DCIM").join(n)).unwrap()))
        .collect();

    let import = app
        .create_import(library, source.to_str().unwrap(), root.id, ImportLayout::YearMonth)
        .await
        .unwrap();
    let planned = wait_job(&app, import.plan_job_id.unwrap()).await;
    assert_eq!(planned.status, JobStatus::Succeeded, "{planned:?}");
    let started = app.start_import(import.id).await.unwrap();
    let copied = wait_job(&app, started.copy_job_id.unwrap()).await;
    assert_eq!(copied.status, JobStatus::Succeeded, "{copied:?}");

    let keys = bucket_keys(&server, "library/").await;
    assert_eq!(keys.iter().filter(|k| !k.contains("/.imgstow/")).count(), 3, "{keys:?}");
    assert!(keys.contains(&"library/.imgstow/root".to_owned()), "{keys:?}");
    // Metadata and thumbnails read the uploaded files from the cache.
    assert_eq!(s3.usage().bytes_downloaded.load(Ordering::Relaxed), 0);
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 3);
    let by_name = |name: &str| page.items.iter().find(|a| a.file_name == name).unwrap().clone();
    // Without a date in the file: the source's time, not the upload time.
    let scan = by_name("scan.png");
    assert_eq!(scan.capture_source, CaptureTimeSource::FileModified);
    assert!(scan.capture_local.starts_with("2019-05-01"), "{}", scan.capture_local);
    let photo = app.get_asset(by_name("photo.jpg").id).await.unwrap();
    assert_eq!(photo.orientation, Some(6));
    assert!(app.thumbnail(photo.summary.id, true).await.is_ok());
    for (name, bytes) in &source_before {
        assert_eq!(&std::fs::read(source.join("DCIM").join(name)).unwrap(), bytes, "{name}");
    }

    // A rescan finds the same objects unchanged and downloads nothing.
    let rescan = wait_job(&app, app.start_scan(root.id).await.unwrap().id).await;
    assert_eq!(
        (rescan.status, rescan.unchanged, rescan.added),
        (JobStatus::Succeeded, 3, 0),
        "{rescan:?}"
    );
    assert_eq!(s3.usage().bytes_downloaded.load(Ordering::Relaxed), 0);

    // Marks go into a sidecar object next to the medium.
    let revision = photo.summary.revision;
    app.update_assets(
        library,
        vec![AssetVersion {
            id: photo.summary.id,
            revision,
        }],
        AssetChanges {
            rating: Some(4),
            ..AssetChanges::default()
        },
    )
    .await
    .unwrap();
    app.sync_sidecars(None).await.unwrap();
    let photo = app.get_asset(photo.summary.id).await.unwrap();
    assert_eq!(photo.locations[0].sidecar_state, SidecarState::Current);
    let keys = bucket_keys(&server, "library/").await;
    let sidecar = keys.iter().find(|k| k.ends_with(".xmp")).expect("a sidecar object");
    let xmp = server
        .client()
        .get_object()
        .bucket("family")
        .key(sidecar)
        .send()
        .await
        .unwrap();
    let xmp = String::from_utf8(xmp.body.collect().await.unwrap().into_bytes().to_vec()).unwrap();
    assert!(xmp.contains("imgstow:Rating=\"4\""), "{xmp}");

    // Purging with the files deletes the object; the others stay.
    let object = format!("library/{}", photo.locations[0].relative_path);
    app.trash_assets(library, vec![photo.summary.id]).await.unwrap();
    let purged = app.purge_assets(library, vec![photo.summary.id], true).await.unwrap();
    assert_eq!(purged.files_deleted, 1, "{purged:?}");
    let keys = bucket_keys(&server, "library/").await;
    assert!(!keys.contains(&object), "{keys:?}");
    assert_eq!(
        keys.iter()
            .filter(|k| !k.contains("/.imgstow/") && !k.ends_with(".xmp"))
            .count(),
        2
    );
    // Referenced objects elsewhere in the bucket are untouched.
    assert_eq!(
        bucket_keys(&server, "shared/").await,
        vec!["shared/theirs.jpg".to_owned()]
    );
}

/// A bucket that keeps refusing uploads stops an import, which keeps what it
/// copied and can be continued; continued later, it finishes without a
/// second copy of anything (M4 robustness: retry, journal).
#[tokio::test]
async fn an_import_stopped_by_a_failing_bucket_continues_without_duplicates() {
    if !tools_present() {
        return;
    }
    let server = TestServer::start().await;
    server.create_bucket("family").await;
    let data = tempfile::tempdir().unwrap();
    let (app, _s3) = s3_app(data.path()).await;
    let library = app.create_library("Family").await.unwrap().id;
    let root = app
        .add_s3_root(library, managed_request(&server, "library"))
        .await
        .unwrap();
    let source = data.path().join("card");
    std::fs::create_dir_all(source.join("DCIM")).unwrap();
    for (name, fixture_name) in [
        ("a.jpg", "exif-full-rot6.jpg"),
        ("b.jpg", "exif-south-west.jpg"),
        ("c.png", "no-exif.png"),
    ] {
        std::fs::write(source.join("DCIM").join(name), fixture(fixture_name)).unwrap();
    }
    let import = app
        .create_import(library, source.to_str().unwrap(), root.id, ImportLayout::Flat)
        .await
        .unwrap();
    assert_eq!(
        wait_job(&app, import.plan_job_id.unwrap()).await.status,
        JobStatus::Succeeded
    );

    // The second upload and every one after it is refused.
    server.fail_next(Some("PutObject"), 1);
    let started = app.start_import(import.id).await.unwrap();
    let first = wait_job(&app, started.copy_job_id.unwrap()).await;
    let after_first = app.get_import(import.id).await.unwrap();
    // One refusal is retried by the SDK: this run finishes.
    assert_eq!(first.status, JobStatus::Succeeded, "{first:?}");
    assert_eq!(after_first.summary.committed, 3);

    // A second import, stopped by a lasting fault.
    let more = data.path().join("card2");
    std::fs::create_dir_all(&more).unwrap();
    for (name, fixture_name) in [("d.jpg", "similar-base.jpg"), ("e.jpg", "similar-other.jpg")] {
        std::fs::write(more.join(name), fixture(fixture_name)).unwrap();
    }
    let second = app
        .create_import(library, more.to_str().unwrap(), root.id, ImportLayout::Flat)
        .await
        .unwrap();
    assert_eq!(
        wait_job(&app, second.plan_job_id.unwrap()).await.status,
        JobStatus::Succeeded
    );
    // While the bucket refuses writes, the import does not start.
    server.fail_next(Some("PutObject"), 1000);
    let refused = app.start_import(second.id).await;
    assert!(matches!(refused, Err(AppError::Unavailable(_))), "{refused:?}");
    assert_eq!(
        app.get_import(second.id).await.unwrap().status,
        imgstow_application::model::ImportStatus::Planned
    );
    // It fails after the write check and the first upload.
    server.fail_after(Some("PutObject"), 2, 1000);
    let started = app.start_import(second.id).await.unwrap();
    let stopped = wait_job(&app, started.copy_job_id.unwrap()).await;
    assert_eq!(stopped.status, JobStatus::Failed, "{stopped:?}");
    let stopped_import = app.get_import(second.id).await.unwrap();
    assert_eq!(stopped_import.status, imgstow_application::model::ImportStatus::Planned);
    assert!(
        stopped_import
            .message
            .as_deref()
            .is_some_and(|m| m.contains("continued")),
        "{stopped_import:?}"
    );
    assert_eq!(stopped_import.summary.committed, 1, "{stopped_import:?}");

    // The service is back: continuing finishes, nothing is there twice.
    server.fail_next(None, 0);
    let continued = app.start_import(second.id).await.unwrap();
    let done = wait_job(&app, continued.copy_job_id.unwrap()).await;
    assert_eq!(done.status, JobStatus::Succeeded, "{done:?}");
    let keys = bucket_keys(&server, "library/").await;
    let media: Vec<_> = keys.iter().filter(|k| !k.contains("/.imgstow/")).collect();
    assert_eq!(media.len(), 5, "{keys:?}");
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 5);
    assert!(page.items.iter().all(|a| a.available), "{:?}", page.items);
}

/// ADR 0061: a backup leaves S3 credentials out. In the restored catalog the
/// root is kept (same id, same media); it cannot be read until its
/// credentials are entered again, wrong ones are refused, right ones are
/// kept beside the catalog and the root works again.
#[tokio::test]
async fn a_restored_catalog_gets_its_s3_credentials_again() {
    if imgstow_catalog::testing::on_postgres() {
        // Backups of a catalog on PostgreSQL come with pg_dump (M6 step 3b).
        return;
    }
    use imgstow_application::s3::S3CredentialsRequest;

    let server = TestServer::start().await;
    server.create_bucket("family").await;
    let first = tempfile::tempdir().unwrap();
    let (app, _) = s3_app(first.path()).await;
    let library = app.create_library("Family").await.unwrap().id;
    let mut request = managed_request(&server, "2024");
    request.managed = false;
    let root = app.add_s3_root(library, request).await.unwrap();
    let backups = tempfile::tempdir().unwrap();
    let report = app.create_backup(backups.path().to_str().unwrap()).await.unwrap();
    let snapshot = std::fs::read(PathBuf::from(&report.path).join("catalog.sqlite3")).unwrap();
    assert!(
        !String::from_utf8_lossy(&snapshot).contains(SECRET_KEY),
        "no secret in a backup"
    );
    assert!(
        !std::fs::read_dir(&report.path)
            .unwrap()
            .any(|e| e.unwrap().file_name().to_string_lossy().contains("secret")),
        "the secret store is not part of a backup"
    );

    // The new installation: the catalog only, without `secrets/`.
    let second = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(second.path().join("db")).unwrap();
    std::fs::write(second.path().join("db/catalog.sqlite3"), &snapshot).unwrap();
    let (app, _) = s3_app(second.path()).await;
    let roots = app.list_storage_roots(library).await.unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].id, root.id, "the same root, so its media keep their place");

    let scan = app.start_scan(root.id).await.unwrap();
    let job = wait_job(&app, scan.id).await;
    assert_ne!(
        job.status,
        JobStatus::Succeeded,
        "without credentials nothing is read: {job:?}"
    );

    let wrong = app
        .set_s3_credentials(
            root.id,
            S3CredentialsRequest {
                access_key_id: ACCESS_KEY.into(),
                secret_access_key: Secret::new("not-the-secret-key-0000000"),
            },
        )
        .await;
    assert!(wrong.is_err(), "wrong credentials are refused");
    assert!(!second.path().join("secrets").join(format!("{}.json", root.id)).exists());

    app.set_s3_credentials(
        root.id,
        S3CredentialsRequest {
            access_key_id: ACCESS_KEY.into(),
            secret_access_key: Secret::new(SECRET_KEY),
        },
    )
    .await
    .unwrap();
    let scan = app.start_scan(root.id).await.unwrap();
    let job = wait_job(&app, scan.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
}
