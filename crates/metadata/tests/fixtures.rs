//! Metadata extraction against the generated fixtures in tests/fixtures/media.
//!
//! Tests that need libvips or ffprobe are skipped with a notice when the tool
//! is missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1 is set (as in CI), in
//! which case a missing tool fails the test.

use imgstow_application::ports::MetadataReader;
use imgstow_domain::{CaptureTimeSource, MediaFormat};
use imgstow_metadata::{MediaMetadataReader, MetadataTools, exif};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

fn reader() -> MediaMetadataReader {
    MediaMetadataReader::new(MetadataTools::discover(None))
}

/// Returns false (skip) when `tool` is not installed and tools are optional.
fn have(tool: &str) -> bool {
    let present = std::process::Command::new(tool)
        .arg(if tool == "ffprobe" { "-version" } else { "--version" })
        .output()
        .is_ok_and(|o| o.status.success());
    if !present {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "{tool} is required but not installed"
        );
        eprintln!("skipping: {tool} is not installed");
    }
    present
}

#[test]
fn exif_full_record() {
    let data = exif::read_file(&fixture("exif-full-rot6.jpg")).unwrap().unwrap();
    let t = data.capture_time.unwrap();
    assert_eq!(t.source, CaptureTimeSource::ExifOriginal);
    assert_eq!(t.local_string(), "2023-07-14T18:30:05");
    assert_eq!(t.offset_string().as_deref(), Some("+02:00"));
    assert_eq!(data.orientation, Some(6));
    assert_eq!(data.camera_make.as_deref(), Some("TestMaker"));
    assert_eq!(data.camera_model.as_deref(), Some("TestCam 1"));
    assert_eq!(data.lens_model.as_deref(), Some("TestLens 50mm"));
    let (lat, lon) = data.gps.unwrap();
    assert!(
        (lat - 47.3769).abs() < 1e-4 && (lon - 8.5417).abs() < 1e-4,
        "{lat} {lon}"
    );
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
}

#[test]
fn exif_fallbacks_and_invalid_values() {
    let digitized = exif::read_file(&fixture("exif-digitized-only.jpg")).unwrap().unwrap();
    let t = digitized.capture_time.unwrap();
    assert_eq!(
        (t.source, t.offset),
        (CaptureTimeSource::ExifDigitized, None),
        "unknown offset stays unknown"
    );

    let placeholder = exif::read_file(&fixture("exif-placeholder-date.jpg")).unwrap().unwrap();
    assert_eq!(placeholder.capture_time, None);
    assert_eq!(placeholder.warnings.len(), 1, "{:?}", placeholder.warnings);

    let sw = exif::read_file(&fixture("exif-south-west.jpg")).unwrap().unwrap();
    let (lat, lon) = sw.gps.unwrap();
    assert!(
        lat < -33.0 && lon < -151.0,
        "southern and western hemispheres are negative: {lat} {lon}"
    );

    assert_eq!(exif::read_file(&fixture("no-exif.png")).unwrap(), None);
    // Damaged input never panics; it yields warnings or nothing.
    for name in ["truncated.jpg", "not-an-image.jpg"] {
        let _ = exif::read_file(&fixture(name)).unwrap();
    }
}

#[tokio::test]
async fn jpeg_dimensions_and_orientation_from_libvips() {
    if !have("vipsheader") {
        return;
    }
    let m = reader()
        .read(&fixture("exif-full-rot6.jpg"), MediaFormat::Jpeg)
        .await
        .unwrap();
    assert_eq!((m.width, m.height, m.orientation), (Some(64), Some(48), Some(6)));
    assert_eq!(m.camera_make.as_deref(), Some("TestMaker"));
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

#[tokio::test]
async fn heif_family_is_already_oriented_by_the_decoder() {
    if !have("vipsheader") {
        return;
    }
    let m = reader().read(&fixture("photo.avif"), MediaFormat::Avif).await.unwrap();
    assert_eq!((m.width, m.height), (Some(48), Some(64)));
    assert_eq!(m.orientation, None, "libheif applies irot/imir; no second rotation");
}

#[tokio::test]
async fn file_names_with_vips_option_syntax_are_read_literally() {
    if !have("vipsheader") {
        return;
    }
    let m = reader()
        .read(&fixture("name[shrink=2].jpg"), MediaFormat::Jpeg)
        .await
        .unwrap();
    assert_eq!(
        (m.width, m.height),
        (Some(40), Some(30)),
        "not shrunk, not another file"
    );
}

#[tokio::test]
async fn broken_images_degrade_to_warnings() {
    if !have("vipsheader") {
        return;
    }
    let m = reader()
        .read(&fixture("not-an-image.jpg"), MediaFormat::Jpeg)
        .await
        .unwrap();
    assert_eq!((m.width, m.height), (None, None));
    assert!(!m.warnings.is_empty());
    let _ = reader()
        .read(&fixture("truncated.jpg"), MediaFormat::Jpeg)
        .await
        .unwrap();
}

#[tokio::test]
async fn video_probe() {
    if !have("ffprobe") {
        return;
    }
    let m = reader()
        .read(&fixture("video-rot90.mp4"), MediaFormat::Mp4)
        .await
        .unwrap();
    assert_eq!((m.width, m.height, m.orientation), (Some(64), Some(48), Some(8)));
    assert!(
        m.duration_ms.is_some_and(|d| (900..=1100).contains(&d)),
        "{:?}",
        m.duration_ms
    );
    assert_eq!(
        (m.video_codec.as_deref(), m.audio_codec.as_deref()),
        (Some("h264"), Some("aac"))
    );
    let t = m.capture_time.unwrap();
    assert_eq!(
        (t.source, t.local_string()),
        (CaptureTimeSource::ContainerCreation, "2022-05-01T10:20:30".into())
    );
    assert_eq!(m.gps, Some((47.3769, 8.5417)));

    let err = reader().read(&fixture("not-an-image.jpg"), MediaFormat::Mp4).await;
    assert!(err.is_err());
}

#[tokio::test]
async fn missing_tool_is_reported_not_fatal() {
    let tools = MetadataTools {
        vipsheader: "imgstow-missing-vipsheader".into(),
        ffprobe: "imgstow-missing-ffprobe".into(),
        timeout: std::time::Duration::from_secs(5),
    };
    let reader = MediaMetadataReader::new(tools);
    let m = reader
        .read(&fixture("exif-full-rot6.jpg"), MediaFormat::Jpeg)
        .await
        .unwrap();
    assert!(
        m.warnings.iter().any(|w| w.contains("not installed")),
        "{:?}",
        m.warnings
    );
    assert!(m.capture_time.is_some(), "EXIF still works without libvips");
    assert_eq!(m.orientation, Some(6), "falls back to the EXIF orientation");
    let status = reader.tools().await;
    assert!(status.iter().all(|t| !t.available));
}
