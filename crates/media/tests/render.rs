//! Rendering against the generated fixtures. Tool-dependent tests skip with a
//! notice unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::AppError;
use imgstow_application::ports::ThumbnailRenderer;
use imgstow_domain::MediaFormat;
use imgstow_media::{MediaRenderer, RenderTools};
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

fn have(tool: &str) -> bool {
    let arg = if tool == "ffmpeg" { "-version" } else { "--version" };
    let present = Command::new(tool).arg(arg).output().is_ok_and(|o| o.status.success());
    if !present {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "{tool} is required but not installed"
        );
        eprintln!("skipping: {tool} is not installed");
    }
    present
}

fn dimensions(file: &Path) -> (u32, u32) {
    let out = Command::new("vipsheader").arg("-a").arg(file).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.trim().parse().ok())
            .unwrap_or_else(|| panic!("no {key} in {text}"))
    };
    assert!(
        !text.lines().any(|l| l.starts_with("orientation:")),
        "thumbnail must carry no orientation tag"
    );
    (field("width:"), field("height:"))
}

/// RGB values of one pixel, via `vips getpoint`.
fn pixel(file: &Path, x: u32, y: u32) -> Vec<f64> {
    let out = Command::new("vips")
        .arg("getpoint")
        .arg(file)
        .arg(x.to_string())
        .arg(y.to_string())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect()
}

fn digest(file: &Path) -> (Vec<u8>, std::time::SystemTime) {
    (
        std::fs::read(file).unwrap(),
        std::fs::metadata(file).unwrap().modified().unwrap(),
    )
}

async fn renderer() -> MediaRenderer {
    MediaRenderer::detect(RenderTools::discover(None)).await
}

#[tokio::test]
async fn jpeg_orientation_is_applied_exactly_once() {
    if !have("vipsthumbnail") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("t.jpg");
    let source = fixture("exif-full-rot6.jpg");
    let before = digest(&source);
    renderer()
        .await
        .render(&source, MediaFormat::Jpeg, 32, &out)
        .await
        .unwrap();
    assert_eq!(
        dimensions(&out),
        (24, 32),
        "landscape pixels with orientation 6 display as portrait"
    );
    // The blue marker sits top-left in the stored pixels; rotated 90° clockwise it is top-right.
    let top_right = pixel(&out, 22, 1);
    let top_left = pixel(&out, 1, 1);
    assert!(
        top_right[2] > 150.0 && top_right[0] < 100.0,
        "marker top-right: {top_right:?}"
    );
    assert!(top_left[0] > 150.0, "no marker top-left: {top_left:?}");
    assert_eq!(digest(&source), before, "original unchanged");
}

#[tokio::test]
async fn heif_family_png_and_bracket_names() {
    if !have("vipsthumbnail") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = renderer().await;
    let out = dir.path().join("avif.jpg");
    r.render(&fixture("photo.avif"), MediaFormat::Avif, 32, &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (24, 32), "no double rotation for HEIF/AVIF");

    let out = dir.path().join("png.jpg");
    r.render(&fixture("no-exif.png"), MediaFormat::Png, 320, &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (30, 20), "small images are not upscaled");

    let out = dir.path().join("bracket.jpg");
    r.render(&fixture("name[shrink=2].jpg"), MediaFormat::Jpeg, 320, &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (40, 30));
}

#[tokio::test]
async fn video_poster_frame_respects_rotation() {
    if !have("ffmpeg") || !have("vipsthumbnail") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("v.jpg");
    let source = fixture("video-rot90.mp4");
    let before = digest(&source);
    renderer()
        .await
        .render(&source, MediaFormat::Mp4, 32, &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (24, 32));
    assert_eq!(digest(&source), before);
}

#[tokio::test]
async fn broken_content_is_unsupported() {
    if !have("vipsthumbnail") || !have("ffmpeg") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = renderer().await;
    for (name, format) in [
        ("not-an-image.jpg", MediaFormat::Jpeg),
        ("not-an-image.jpg", MediaFormat::Mp4),
        ("truncated.jpg", MediaFormat::Jpeg),
    ] {
        let out = dir.path().join(format!("{name}-{}.jpg", format.as_str()));
        match r.render(&fixture(name), format, 64, &out).await {
            Err(AppError::Unsupported(_)) => {}
            // libvips may recover a truncated JPEG (grey lower part); that is acceptable.
            Ok(()) if name == "truncated.jpg" => {}
            other => panic!("{name} as {format:?}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn missing_tools_are_unavailable_not_content_failures() {
    let r = MediaRenderer::detect(RenderTools {
        vipsthumbnail: "imgstow-missing-vipsthumbnail".into(),
        ffmpeg: "imgstow-missing-ffmpeg".into(),
        timeout: std::time::Duration::from_secs(5),
    })
    .await;
    assert!(r.generator().contains("vips-missing") && r.generator().contains("ffmpeg-missing"));
    let dir = tempfile::tempdir().unwrap();
    let err = r
        .render(&fixture("no-exif.png"), MediaFormat::Png, 64, &dir.path().join("x.jpg"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
    let err = r
        .render(&fixture("no-exif.png"), MediaFormat::Png, 1, &dir.path().join("x.jpg"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
    assert!(r.tools().await.iter().all(|t| !t.available));
}
