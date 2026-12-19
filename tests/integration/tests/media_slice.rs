//! The M0 media slice with every real adapter: a folder of fixtures is
//! scanned, metadata is extracted, thumbnails are rendered and the catalog
//! returns the expected timeline. Skips with a notice when libvips/FFmpeg are
//! missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{PageStart, TimelineFilter};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{CaptureTimeSource, JobStatus};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::path::PathBuf;
use std::sync::Arc;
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

#[tokio::test]
async fn folder_to_timeline_with_real_metadata_and_thumbnails() {
    if !tools_present() {
        return;
    }
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let media = tempfile::tempdir().unwrap();
    for name in [
        "exif-full-rot6.jpg",
        "exif-digitized-only.jpg",
        "photo.avif",
        "video-rot90.mp4",
        "not-an-image.jpg",
    ] {
        std::fs::copy(fixtures.join(name), media.path().join(name)).unwrap();
    }
    let data = tempfile::tempdir().unwrap();
    let app = App::new(
        Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap()),
        Arc::new(FilesystemStorage::new()),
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
    let library = app.create_library("Slice").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let job = loop {
        let j = app.get_job(job.id).await.unwrap();
        if j.status.is_terminal() {
            break j;
        }
        assert!(Instant::now() < deadline, "scan did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    // All five files are cataloged; the broken one only produces a warning.
    assert_eq!(
        (job.status, job.added, job.error_count),
        (JobStatus::Succeeded, 5, 0),
        "{job:?}"
    );
    assert!(job.warning_count >= 1);

    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    let by_name = |n: &str| page.items.iter().find(|a| a.file_name == n).unwrap().clone();

    let rot6 = by_name("exif-full-rot6.jpg");
    assert_eq!(
        (rot6.capture_local.as_str(), rot6.capture_offset.as_deref()),
        ("2023-07-14T18:30:05", Some("+02:00"))
    );
    assert_eq!((rot6.width, rot6.height), (Some(48), Some(64)), "display dimensions");
    let video = by_name("video-rot90.mp4");
    assert_eq!(video.capture_source, CaptureTimeSource::ContainerCreation);
    assert_eq!((video.width, video.height), (Some(48), Some(64)));
    assert!(video.duration_ms.is_some());
    let avif = by_name("photo.avif");
    assert_eq!((avif.width, avif.height), (Some(48), Some(64)));
    let broken = by_name("not-an-image.jpg");
    assert_eq!(
        broken.capture_source,
        CaptureTimeSource::FileModified,
        "cataloged unchanged, with a fallback time"
    );

    // Newest first: the 2023 photo precedes the 2022 video and the 2019 photo.
    let order: Vec<_> = page.items.iter().map(|a| a.file_name.as_str()).collect();
    let pos = |n: &str| order.iter().position(|x| *x == n).unwrap();
    assert!(
        pos("exif-full-rot6.jpg") < pos("video-rot90.mp4") && pos("video-rot90.mp4") < pos("exif-digitized-only.jpg")
    );

    for name in ["exif-full-rot6.jpg", "photo.avif", "video-rot90.mp4"] {
        let thumb = app.thumbnail(by_name(name).id, false).await.unwrap();
        assert!(std::fs::metadata(&thumb).unwrap().len() > 0, "{name}");
        assert!(
            thumb.starts_with(data.path().join("cache")),
            "derivatives live in the cache, never next to originals"
        );
    }
    let err = app.thumbnail(broken.id, false).await.unwrap_err();
    assert!(matches!(err, imgstow_application::AppError::Unsupported(_)), "{err:?}");

    // Nothing was written into the media folder.
    let mut names: Vec<_> = std::fs::read_dir(media.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names.len(), 5, "{names:?}");
}
