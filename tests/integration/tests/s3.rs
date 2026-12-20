//! S3 storage through the whole application (STO-02, M4 step 1, ADR 0047): a
//! bucket prefix on an S3 server in the test process is cataloged read-only
//! with real metadata, sidecars, thumbnails and video playback; a rescan
//! downloads nothing again, a deleted object becomes missing, and a stopped
//! service makes the root offline without marking anything missing. The
//! objects are only read. Skips with a notice when libvips/FFmpeg are
//! missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{PageStart, TimelineFilter};
use imgstow_application::s3::{S3RootRequest, Secret};
use imgstow_application::storage_router::StorageRouter;
use imgstow_application::{App, AppConfig, AppError, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{Availability, JobId, JobStatus, Presence};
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
        Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap()),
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
