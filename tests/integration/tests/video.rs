//! Videos with every real adapter (M3): the format matrix is scanned, and each
//! video is played from its original or marked for a converted preview.
//! Originals stay byte-identical. Skips with a notice when libvips/FFmpeg are
//! missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{AssetSummary, PageStart, TimelineFilter};
use imgstow_application::video::VideoPlayback;
use imgstow_application::{App, AppConfig, AppError, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::JobStatus;
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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

/// The fixtures are small: originals are compared byte by byte.
fn content(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

struct Library {
    app: App,
    media: tempfile::TempDir,
    _data: tempfile::TempDir,
    assets: BTreeMap<String, AssetSummary>,
    originals: BTreeMap<String, Vec<u8>>,
}

impl Library {
    fn originals_unchanged(&self) {
        for (name, bytes) in &self.originals {
            assert!(&content(&self.media.path().join(name)) == bytes, "{name} changed");
        }
    }
}

async fn scanned(names: &[&str]) -> Library {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let media = tempfile::tempdir().unwrap();
    let mut originals = BTreeMap::new();
    for name in names {
        let target = media.path().join(name);
        std::fs::copy(fixtures.join(name), &target).unwrap();
        originals.insert((*name).to_owned(), content(&target));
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
    let library = app.create_library("Videos").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let j = app.get_job(job.id).await.unwrap();
        if j.status.is_terminal() {
            assert_eq!(j.status, JobStatus::Succeeded, "{j:?}");
            break;
        }
        assert!(Instant::now() < deadline, "scan did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    let assets = page.items.into_iter().map(|a| (a.file_name.clone(), a)).collect();
    Library {
        app,
        media,
        _data: data,
        assets,
        originals,
    }
}

/// MED-01.3 and VID-01.1: container and codecs decide together whether the
/// original is played; the rest is marked for a converted preview.
#[tokio::test]
async fn the_format_matrix_is_played_from_originals_or_marked_for_conversion() {
    if !tools_present() {
        return;
    }
    let lib = scanned(&[
        "video-rot90.mp4",
        "video-h264.mov",
        "video-vp9.webm",
        "video-hevc.mkv",
        "video-mjpeg.avi",
        "video-h264-10bit.mp4",
        "video-truncated.mov",
    ])
    .await;
    assert_eq!(lib.assets.len(), 7, "every file is cataloged, the broken one too");
    let expected = [
        ("video-rot90.mp4", VideoPlayback::Original, Some("video/mp4")),
        ("video-h264.mov", VideoPlayback::Original, Some("video/mp4")),
        ("video-vp9.webm", VideoPlayback::Original, Some("video/webm")),
        ("video-hevc.mkv", VideoPlayback::Converted, None),
        ("video-mjpeg.avi", VideoPlayback::Converted, None),
        // A codec browsers play in a profile some do not (10 bits): the
        // original is tried first and the viewer falls back to a conversion.
        ("video-h264-10bit.mp4", VideoPlayback::Original, Some("video/mp4")),
    ];
    for (name, playback, content_type) in expected {
        let id = lib.assets[name].id;
        let detail = lib.app.get_asset(id).await.unwrap();
        let info = detail.video.expect("videos have playback facts");
        assert_eq!(info.playback, playback, "{name}");
        assert!(info.missing_decoders.is_empty(), "{name}: {:?}", info.missing_decoders);
        match (lib.app.playable_video(id).await, content_type) {
            (Ok(video), Some(t)) => {
                assert_eq!(video.content_type, t, "{name}");
                assert_eq!(video.path, lib.media.path().join(name));
            }
            (Err(AppError::Unsupported(_)), None) => {}
            (other, _) => panic!("{name}: {:?}", other.map(|v| v.content_type)),
        }
    }
    // The truncated file has no codec facts: nothing can be played.
    let broken = lib.assets["video-truncated.mov"].id;
    let info = lib.app.get_asset(broken).await.unwrap().video.unwrap();
    assert_eq!(info.playback, VideoPlayback::Unavailable);
    assert!(lib.app.playable_video(broken).await.is_err());
    lib.originals_unchanged();
}
