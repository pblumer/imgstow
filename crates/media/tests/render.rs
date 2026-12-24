//! Rendering against the generated fixtures. Tool-dependent tests skip with a
//! notice unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::AppError;
use imgstow_application::ports::ThumbnailRenderer;
use imgstow_domain::{EditRecipe, MediaFormat};
use imgstow_media::{MediaRenderer, RenderTools};
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

fn have(tool: &str) -> bool {
    let arg = if tool.starts_with("ff") {
        "-version"
    } else {
        "--version"
    };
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

/// The tools shipped for Windows decode no HEVC on purpose (ADR 0073).
/// `IMGSTOW_TOOLS_WITHOUT_HEVC=1` says so: HEVC files must then be refused as
/// unsupported, and conversions are tested with H.264.
fn without_hevc() -> bool {
    std::env::var("IMGSTOW_TOOLS_WITHOUT_HEVC").as_deref() == Ok("1")
}

fn conversion_source() -> &'static str {
    if without_hevc() {
        "video-h264.mov"
    } else {
        "video-hevc.mkv"
    }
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

/// Every video container of the format matrix gets a poster frame, and the
/// renderer knows the decoders of the installed FFmpeg (MED-01.3).
#[tokio::test]
async fn video_format_matrix_renders_poster_frames() {
    if !have("ffmpeg") || !have("vipsthumbnail") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = renderer().await;
    for (name, format) in [
        ("video-h264.mov", MediaFormat::Mov),
        ("video-vp9.webm", MediaFormat::Webm),
        ("video-hevc.mkv", MediaFormat::Mkv),
        ("video-mjpeg.avi", MediaFormat::Avi),
        ("video-h264-10bit.mp4", MediaFormat::Mp4),
    ] {
        let source = fixture(name);
        let before = digest(&source);
        let out = dir.path().join(format!("{name}.jpg"));
        if name == "video-hevc.mkv" && without_hevc() {
            let refused = r.render(&source, format, 32, &out).await;
            assert!(matches!(refused, Err(AppError::Unsupported(_))), "{refused:?}");
            continue;
        }
        r.render(&source, format, 32, &out).await.unwrap();
        assert_eq!(dimensions(&out), (32, 24), "{name}");
        assert_eq!(digest(&source), before, "{name}");
    }
    let out = dir.path().join("truncated.jpg");
    assert!(matches!(
        r.render(&fixture("video-truncated.mov"), MediaFormat::Mov, 32, &out)
            .await,
        Err(AppError::Unsupported(_))
    ));
    let decoders = r.video_decoders().expect("the decoder list is read");
    for codec in ["h264", "vp9", "mjpeg", "aac", "opus", "pcm_s16le"] {
        assert!(decoders.contains(codec), "{codec}");
    }
    assert_eq!(decoders.contains("hevc"), !without_hevc());
}

/// Converted previews (VID-01.1, ADR 0042): VP9 and Opus in WebM, rotation
/// applied, never enlarged, progress up to 1, checked by ffprobe; a cancel
/// stops FFmpeg and leaves no claim of success.
#[tokio::test]
async fn converted_previews_are_vp9_webm_and_can_be_cancelled() {
    use imgstow_application::video::VideoPreviewRequest;
    use std::sync::Mutex;
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = renderer().await;
    let cancel = tokio_util::sync::CancellationToken::new();
    // (file, longest edge asked for, expected size, audio codec of the result)
    for (name, edge, size, audio) in [
        (conversion_source(), 1280, (64, 48), Some("opus")),
        ("video-mjpeg.avi", 32, (32, 24), Some("opus")),
        ("video-rot90.mp4", 1280, (48, 64), None),
    ] {
        let source = fixture(name);
        let before = digest(&source);
        let out = dir.path().join(format!("{name}.webm"));
        let seen = Mutex::new(Vec::new());
        let request = VideoPreviewRequest {
            max_edge: edge,
            duration_ms: Some(1000),
            audio: audio.is_some(),
        };
        r.convert_video_preview(&source, &request, &out, &|p| seen.lock().unwrap().push(p), &cancel)
            .await
            .unwrap();
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.last(), Some(&1.0), "{name}: {seen:?}");
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{name}: {seen:?}");
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout).replace("\r\n", "\n");
        let mut expected = format!("vp9,{},{}\n", size.0, size.1);
        if let Some(a) = audio {
            expected.push_str(&format!("{a}\n"));
        }
        assert_eq!(text, expected, "{name}");
        assert_eq!(digest(&source), before, "{name}");
    }
    // Cancelled before it starts: FFmpeg is stopped and an error returned.
    cancel.cancel();
    let out = dir.path().join("cancelled.webm");
    let request = VideoPreviewRequest {
        max_edge: 1280,
        duration_ms: Some(1000),
        audio: true,
    };
    let err = r
        .convert_video_preview(&fixture(conversion_source()), &request, &out, &|_| {}, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
    // A wrong expected duration fails the check of the result.
    let fresh = tokio_util::sync::CancellationToken::new();
    let wrong = VideoPreviewRequest {
        duration_ms: Some(9000),
        ..request
    };
    let err = r
        .convert_video_preview(&fixture(conversion_source()), &wrong, &out, &|_| {}, &fresh)
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::Unsupported(ref m) if m.contains("not valid")),
        "{err:?}"
    );
}

/// Video exports (VID-01.2, ADR 0044): every format the installed FFmpeg can
/// make, with the recipe applied (clip, quarter turn, sound), checked by
/// ffprobe; shrinking, muting and cancelling.
#[tokio::test]
async fn video_exports_apply_the_recipe_in_every_available_format() {
    use imgstow_application::video_export::{VideoEncoding, VideoFormat, VideoJob, VideoQuality, video_format_options};
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = renderer().await;
    let cancel = tokio_util::sync::CancellationToken::new();
    let probe = |file: &Path| {
        let out = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,codec_name,width,height:format=duration",
            ])
            .args(["-of", "json"])
            .arg(file)
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let source = fixture(conversion_source());
    let before = digest(&source);
    let options = video_format_options(r.video_encoders().as_ref());
    let available: Vec<VideoFormat> = options.iter().filter(|o| o.available).map(|o| o.format).collect();
    assert!(available.contains(&VideoFormat::WebmVp9), "{options:?}");
    for format in available {
        let mut recipe = imgstow_domain::EditRecipe::default();
        recipe.video.trim_start_ms = 200;
        recipe.video.trim_end_ms = Some(700);
        recipe.geometry.quarter_turns = 1;
        let job = VideoJob {
            encoding: VideoEncoding {
                format,
                quality: VideoQuality::Medium,
                max_edge: None,
                keep_audio: true,
            },
            recipe,
            source_duration_ms: Some(1000),
            source_has_audio: true,
        };
        let out = dir.path().join(format!("{format:?}.{}", format.extension()));
        let seen = std::sync::Mutex::new(Vec::new());
        r.export_video(&source, &job, &out, &|p| seen.lock().unwrap().push(p), &cancel)
            .await
            .unwrap_or_else(|e| panic!("{format:?}: {e}"));
        assert_eq!(seen.into_inner().unwrap().last(), Some(&1.0), "{format:?}");
        let info = probe(&out);
        let streams = info["streams"].as_array().unwrap();
        let (video, audio) = format.codecs();
        assert_eq!(streams[0]["codec_name"], video, "{format:?}");
        assert_eq!(
            (streams[0]["width"].as_u64(), streams[0]["height"].as_u64()),
            (Some(48), Some(64)),
            "{format:?}: turned"
        );
        assert_eq!(streams[1]["codec_name"], audio, "{format:?}");
        let duration: f64 = info["format"]["duration"].as_str().unwrap().parse().unwrap();
        assert!((0.4..=0.8).contains(&duration), "{format:?}: {duration}");
    }
    // Muted and shrunk.
    let mut recipe = imgstow_domain::EditRecipe::default();
    recipe.video.mute = true;
    let job = VideoJob {
        encoding: VideoEncoding {
            format: VideoFormat::WebmVp9,
            quality: VideoQuality::Small,
            max_edge: Some(144),
            keep_audio: true,
        },
        recipe,
        source_duration_ms: Some(1000),
        source_has_audio: true,
    };
    let out = dir.path().join("muted.webm");
    r.export_video(&fixture("video-mjpeg.avi"), &job, &out, &|_| {}, &cancel)
        .await
        .unwrap();
    let info = probe(&out);
    let streams = info["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 1, "no sound: {info}");
    assert_eq!(
        (streams[0]["width"].as_u64(), streams[0]["height"].as_u64()),
        (Some(64), Some(48)),
        "never enlarged"
    );
    // Cancelled: stopped, an error, no claim of success.
    cancel.cancel();
    let err = r
        .export_video(&source, &job, &dir.path().join("cancelled.webm"), &|_| {}, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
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
        vipsheader: "imgstow-missing-vipsheader".into(),
        vips: "imgstow-missing-vips".into(),
        ffprobe: "imgstow-missing-ffprobe".into(),
        ffmpeg: "imgstow-missing-ffmpeg".into(),
        timeout: std::time::Duration::from_secs(5),
        max_image_pixels: imgstow_metadata::limits::MAX_IMAGE_PIXELS,
        max_image_bytes: imgstow_metadata::limits::MAX_IMAGE_BYTES,
        max_conversion_time: None,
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

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A PNG that claims 60'000 × 60'000 pixels in a file of a few dozen bytes.
fn png_bomb(path: &Path) {
    let mut ihdr = b"IHDR".to_vec();
    ihdr.extend(60_000u32.to_be_bytes());
    ihdr.extend(60_000u32.to_be_bytes());
    ihdr.extend([8, 0, 0, 0, 0]); // 8-bit greyscale
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(13u32.to_be_bytes());
    png.extend(&ihdr);
    png.extend(crc32(&ihdr).to_be_bytes());
    png.extend(0u32.to_be_bytes());
    png.extend(b"IEND");
    png.extend(crc32(b"IEND").to_be_bytes());
    std::fs::write(path, png).unwrap();
}

/// SEC-01.3: oversized rasters and files are refused before any decoder runs.
/// The tools are deliberately missing: a decode attempt would report them as
/// unavailable, so a content refusal proves that nothing was started.
#[tokio::test]
async fn decompression_bombs_and_huge_files_are_refused_before_decoding() {
    let tools = RenderTools {
        vipsthumbnail: "imgstow-missing-vipsthumbnail".into(),
        vipsheader: "imgstow-missing-vipsheader".into(),
        vips: "imgstow-missing-vips".into(),
        ffprobe: "imgstow-missing-ffprobe".into(),
        ffmpeg: "imgstow-missing-ffmpeg".into(),
        timeout: std::time::Duration::from_secs(5),
        max_image_pixels: imgstow_metadata::limits::MAX_IMAGE_PIXELS,
        max_image_bytes: imgstow_metadata::limits::MAX_IMAGE_BYTES,
        max_conversion_time: None,
    };
    let dir = tempfile::tempdir().unwrap();
    let bomb = dir.path().join("bomb.png");
    png_bomb(&bomb);
    let r = MediaRenderer::detect(tools.clone()).await;
    let err = r
        .render(&bomb, MediaFormat::Png, 320, &dir.path().join("x.jpg"))
        .await
        .unwrap_err();
    match err {
        AppError::Unsupported(reason) => assert!(reason.contains("3600 MP"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(!dir.path().join("x.jpg").exists());

    let small = MediaRenderer::detect(RenderTools {
        max_image_bytes: 16,
        ..tools
    })
    .await;
    let err = small
        .render(
            &fixture("no-exif.png"),
            MediaFormat::Png,
            320,
            &dir.path().join("y.jpg"),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::Unsupported(r) if r.contains("too large")),
        "{err:?}"
    );
}

/// With libvips installed, the bomb is still refused (the check comes first)
/// and a normal image within the limits renders.
#[tokio::test]
async fn limits_leave_normal_images_alone() {
    if !have("vipsthumbnail") {
        return;
    }
    let r = MediaRenderer::detect(RenderTools::discover(None)).await;
    let dir = tempfile::tempdir().unwrap();
    let bomb = dir.path().join("bomb.png");
    png_bomb(&bomb);
    assert!(matches!(
        r.render(&bomb, MediaFormat::Png, 320, &dir.path().join("b.jpg")).await,
        Err(AppError::Unsupported(_))
    ));
    r.render(
        &fixture("no-exif.png"),
        MediaFormat::Png,
        64,
        &dir.path().join("ok.jpg"),
    )
    .await
    .unwrap();
}

/// SEC-01.3: content that only an untrusted libvips loader can read (here
/// SVG behind a .jpg name) is not decoded for a non-RAW format.
#[tokio::test]
async fn untrusted_loaders_are_not_used_for_disguised_files() {
    if !have("vipsthumbnail") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake.jpg");
    std::fs::write(
        &fake,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="red"/></svg>"#,
    )
    .unwrap();
    let r = MediaRenderer::detect(RenderTools::discover(None)).await;
    let out = dir.path().join("x.jpg");
    assert!(r.render(&fake, MediaFormat::Jpeg, 64, &out).await.is_err());
    assert!(!out.exists() || std::fs::metadata(&out).unwrap().len() == 0);
}

/// EDIT-01: an edited render applies the orientation once, then the recipe;
/// the original stays byte-identical and no temporary file is left behind.
#[tokio::test]
async fn edited_renders_apply_orientation_then_the_recipe() {
    if !have("vipsthumbnail") || !have("vips") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let source = fixture("exif-full-rot6.jpg");
    let before = digest(&source);
    let r = renderer().await;

    let out = dir.path().join("plain.jpg");
    r.render_edit(
        &source,
        MediaFormat::Jpeg,
        &imgstow_domain::EditRecipe::default(),
        Some(32),
        &out,
    )
    .await
    .unwrap();
    assert_eq!(dimensions(&out), (24, 32), "orientation 6 displays as portrait");
    let marker = pixel(&out, 21, 2);
    assert!(
        marker[2] > 150.0 && marker[0] < 100.0,
        "blue marker top-right: {marker:?}"
    );

    let mut recipe = imgstow_domain::EditRecipe::default();
    recipe.geometry.quarter_turns = 1;
    recipe.color.black_and_white = true;
    let out = dir.path().join("edited.jpg");
    r.render_edit(&source, MediaFormat::Jpeg, &recipe, Some(32), &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (32, 24), "a quarter turn on top of the orientation");
    let grey = pixel(&out, 29, 21);
    assert!(
        (grey[0] - grey[2]).abs() < 6.0 && (grey[1] - grey[2]).abs() < 6.0,
        "black and white: {grey:?}"
    );

    let full = dir.path().join("full.jpg");
    r.render_edit(
        &source,
        MediaFormat::Jpeg,
        &imgstow_domain::EditRecipe::default(),
        None,
        &full,
    )
    .await
    .unwrap();
    assert_eq!(dimensions(&full), (48, 64), "full resolution, oriented");

    assert_eq!(digest(&source), before, "the original is unchanged");
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(left.is_empty(), "temporary files left: {left:?}");
}

/// `vipsheader -f <field>` of a file.
fn header(file: &Path, field: &str) -> String {
    let out = Command::new("vipsheader")
        .arg("-f")
        .arg(field)
        .arg(file)
        .env("VIPS_WARNING", "0")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// EDIT-01 export: every format is written at the requested size (never
/// enlarged), with the sRGB profile embedded, 16 bits when asked for, and the
/// original unchanged.
#[tokio::test]
async fn exports_write_every_format_with_profile_and_size() {
    if !have("vipsthumbnail") || !have("vips") || !have("vipsheader") {
        return;
    }
    use imgstow_application::photo_export::{PhotoEncoding, PhotoFormat};
    let dir = tempfile::tempdir().unwrap();
    let source = fixture("exif-full-rot6.jpg");
    let before = digest(&source);
    let r = renderer().await;
    let mut recipe = imgstow_domain::EditRecipe::default();
    recipe.geometry.quarter_turns = 1;
    for (format, sixteen_bit, max_edge, size, loader, bits) in [
        (PhotoFormat::Jpeg, false, Some(32), (32, 24), "jpegload", "UCHAR"),
        (PhotoFormat::Png, true, None, (64, 48), "pngload", "USHORT"),
        (PhotoFormat::Tiff, true, Some(40), (40, 30), "tiffload", "USHORT"),
        (PhotoFormat::Webp, false, Some(1000), (64, 48), "webpload", "UCHAR"),
    ] {
        let out = dir.path().join(format!("out.{}", format.extension()));
        let encoding = PhotoEncoding {
            format,
            quality: 85,
            max_edge,
            sixteen_bit,
        };
        r.export_edit(&source, MediaFormat::Jpeg, &recipe, &encoding, &out)
            .await
            .unwrap();
        let dims: (u32, u32) = (
            header(&out, "width").parse().unwrap(),
            header(&out, "height").parse().unwrap(),
        );
        assert_eq!(dims, size, "{format:?}");
        let orientation = header(&out, "orientation");
        assert!(
            orientation.is_empty() || orientation == "1",
            "{format:?} must not ask for a turn: {orientation}"
        );
        assert_eq!(header(&out, "vips-loader"), loader, "{format:?}");
        assert!(header(&out, "format").contains(bits), "{format:?}");
        assert!(
            !header(&out, "icc-profile-data").is_empty(),
            "{format:?} carries an ICC profile"
        );
        assert!(header(&out, "exif-data").is_empty(), "{format:?} carries no EXIF");
    }
    assert_eq!(digest(&source), before, "the original is unchanged");
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(left.is_empty(), "temporary files left: {left:?}");
}

/// Format matrix (MED-01.1): every photo format renders thumbnails and edits
/// upright, from the first frame of an animation, without touching the file.
#[tokio::test]
async fn format_matrix_renders_thumbnails_and_edits() {
    if !have("vipsthumbnail") || !have("vips") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = renderer().await;
    for (name, format) in [
        ("format-rot6.webp", MediaFormat::Webp),
        ("format-rot6.tif", MediaFormat::Tiff),
        ("format-rot6.heic", MediaFormat::Heif),
    ] {
        let source = fixture(name);
        let before = digest(&source);
        let out = dir.path().join(format!("{name}.jpg"));
        if format == MediaFormat::Heif && without_hevc() {
            let refused = r.render(&source, format, 32, &out).await;
            assert!(matches!(refused, Err(AppError::Unsupported(_))), "{refused:?}");
            continue;
        }
        r.render(&source, format, 32, &out).await.unwrap();
        assert_eq!(dimensions(&out), (24, 32), "{name}: shown as portrait");
        // The blue marker of the stored top-left corner ends up top-right.
        let marker = pixel(&out, 22, 1);
        assert!(marker[2] > 150.0 && marker[0] < 100.0, "{name}: marker {marker:?}");

        let mut recipe = EditRecipe::default();
        recipe.color.black_and_white = true;
        let edited = dir.path().join(format!("{name}-edit.jpg"));
        r.render_edit(&source, format, &recipe, Some(64), &edited)
            .await
            .unwrap();
        assert_eq!(dimensions(&edited), (48, 64), "{name}: edit upright");
        let p = pixel(&edited, 30, 40);
        assert!((p[0] - p[2]).abs() <= 3.0, "{name}: black and white {p:?}");
        assert_eq!(digest(&source), before, "{name}: original unchanged");
    }

    // 16 bits per channel with alpha.
    let out = dir.path().join("deep.jpg");
    r.render(&fixture("format-16bit.tif"), MediaFormat::Tiff, 320, &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (30, 20));
    let p = pixel(&out, 10, 10);
    assert!(p[1] > 100.0 && p[0] < 40.0, "green kept: {p:?}");
    let edited = dir.path().join("deep-edit.jpg");
    r.render_edit(
        &fixture("format-16bit.tif"),
        MediaFormat::Tiff,
        &EditRecipe::default(),
        Some(64),
        &edited,
    )
    .await
    .unwrap();
    assert_eq!(dimensions(&edited), (30, 20));

    // An animation shows its first frame (red).
    let out = dir.path().join("gif.jpg");
    r.render(&fixture("format-animated.gif"), MediaFormat::Gif, 320, &out)
        .await
        .unwrap();
    assert_eq!(dimensions(&out), (40, 30), "one frame, not a strip");
    let p = pixel(&out, 20, 15);
    assert!(p[0] > 180.0 && p[1] < 80.0, "first frame: {p:?}");
    let edited = dir.path().join("gif-edit.jpg");
    r.render_edit(
        &fixture("format-animated.gif"),
        MediaFormat::Gif,
        &EditRecipe::default(),
        Some(64),
        &edited,
    )
    .await
    .unwrap();
    assert_eq!(dimensions(&edited), (40, 30));
}

/// Similar photos (ADR 0039): variants of one picture are within the close
/// level (6 bits), a slightly moved series picture within the loose level
/// (11 bits), an unrelated picture far away.
#[tokio::test]
async fn perceptual_hashes_tell_variants_from_other_pictures() {
    if !have("vipsthumbnail") {
        return;
    }
    let r = renderer().await;
    let scratch = tempfile::tempdir().unwrap();
    let mut hashes = std::collections::HashMap::new();
    for name in ["base", "small", "bright", "crop", "burst", "other"] {
        let file = fixture(&format!("similar-{name}.jpg"));
        let hash = r
            .perceptual_hash(&file, MediaFormat::Jpeg, scratch.path())
            .await
            .unwrap();
        hashes.insert(name, hash);
    }
    let d = |a: &str, b: &str| (hashes[a] ^ hashes[b]).count_ones();
    for name in ["small", "bright", "crop", "burst", "other"] {
        eprintln!("base ↔ {name}: {}", d("base", name));
    }
    for variant in ["small", "bright", "crop"] {
        assert!(d("base", variant) <= 6, "{variant}: {}", d("base", variant));
    }
    assert!(d("base", "burst") <= 11, "burst: {}", d("base", "burst"));
    assert!(d("base", "other") > 11, "other: {}", d("base", "other"));
    // Rotated pictures are compared upright: the EXIF-rotated fixture and its
    // HEIC copy agree, and nothing is left in the scratch folder.
    let jpeg = r
        .perceptual_hash(&fixture("exif-full-rot6.jpg"), MediaFormat::Jpeg, scratch.path())
        .await
        .unwrap();
    let webp = r
        .perceptual_hash(&fixture("format-rot6.webp"), MediaFormat::Webp, scratch.path())
        .await
        .unwrap();
    assert!((jpeg ^ webp).count_ones() <= 4, "{jpeg:064b} {webp:064b}");
    assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 0);
    // A video is not compared.
    let err = r
        .perceptual_hash(&fixture("video-rot90.mp4"), MediaFormat::Mp4, scratch.path())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Unsupported(_)), "{err}");
}

/// Photos of phones are often stored in Display P3. Thumbnails carry no
/// profile, so their colours must be sRGB (ADR 0076).
#[tokio::test]
async fn wide_gamut_photos_keep_their_colours() {
    if !have("vipsthumbnail") || !have("vips") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vips = |args: &[&str]| {
        let out = Command::new("vips").args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    vips(&["black", &path("black.v"), "64", "48", "--bands", "3"]);
    vips(&[
        "linear",
        &path("black.v"),
        &path("red.v"),
        "0 0 0",
        "230 60 40",
        "--uchar",
    ]);
    vips(&["copy", &path("red.v"), &path("srgb.v"), "--interpretation", "srgb"]);
    let p3 = path("p3.jpg");
    let target = format!("{p3}[Q=100]");
    vips(&[
        "icc_transform",
        &path("srgb.v"),
        &target,
        "p3",
        "--input-profile",
        "srgb",
    ]);
    let near = |a: &[f64], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 4.0);
    let stored = pixel(Path::new(&p3), 30, 20);
    assert!(!near(&stored, [230.0, 60.0, 40.0]), "stored as P3: {stored:?}");

    let out = dir.path().join("thumb.jpg");
    let renderer = MediaRenderer::detect(RenderTools::discover(None)).await;
    renderer
        .render(Path::new(&p3), MediaFormat::Jpeg, 32, &out)
        .await
        .unwrap();
    let shown = pixel(&out, 15, 10);
    assert!(near(&shown, [230.0, 60.0, 40.0]), "{shown:?}");
}

/// A real RAW file per format (`scripts/fetch-raw-samples.sh`): upright, whole
/// and as bright as the camera's own preview, roughly. Needs a libvips with
/// LibRaw (8.19), as in the installers and on Arch Linux.
#[tokio::test]
async fn real_raw_photos_are_upright_and_well_exposed() {
    let Some(dir) = std::env::var_os("IMGSTOW_RAW_SAMPLES").map(PathBuf::from) else {
        eprintln!("skipped: IMGSTOW_RAW_SAMPLES is not set");
        return;
    };
    let out = tempfile::tempdir().unwrap();
    let renderer = MediaRenderer::detect(RenderTools::discover(None)).await;
    let mut wrong = Vec::new();
    for (name, (width, height)) in [
        ("canon_350d.cr2", (3, 2)),
        ("canon_eosr_craw.cr3", (3, 2)),
        ("fuji_xt1.raf", (3, 2)),
        ("iphone12pro.dng", (3, 4)),
        ("nikon_d40.nef", (3, 2)),
        ("olympus_c5050z.orf", (3, 4)),
        ("panasonic_gf1.rw2", (16, 9)),
        ("sony_nex3.arw", (3, 2)),
    ] {
        let source = dir.join(name);
        let format = MediaFormat::from_file_name(name).unwrap();
        let before = digest(&source);
        for edge in [320, 2048] {
            let file = out.path().join(format!("{name}-{edge}.jpg"));
            renderer.render(&source, format, edge, &file).await.unwrap();
            let (w, h) = dimensions(&file);
            assert_eq!(w.max(h), edge, "{name}");
            let ratio = f64::from(w * height) / f64::from(h * width);
            assert!((ratio - 1.0).abs() < 0.02, "{name}: {w} x {h}");
            let average = Command::new("vips").arg("avg").arg(&file).output().unwrap();
            let average: f64 = String::from_utf8_lossy(&average.stdout).trim().parse().unwrap();
            eprintln!("{name} {edge}: {w} x {h}, average {average:.0}");
            wrong.extend((!(40.0..=200.0).contains(&average)).then(|| format!("{name} {edge}: {average:.0}")));
        }
        assert_eq!(digest(&source), before, "{name} is unchanged");
    }
    assert!(wrong.is_empty(), "too dark or too bright: {wrong:?}");
}
