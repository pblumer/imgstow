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

/// Video format matrix (MED-01.3): container and codecs are read separately
/// for every container imgstow catalogs; a truncated file is an error, not a
/// crash.
#[tokio::test]
async fn video_format_matrix_reads_container_and_codecs() {
    if !have("ffprobe") {
        return;
    }
    let cases = [
        (
            "video-h264.mov",
            MediaFormat::Mov,
            "h264",
            "aac",
            Some("2021-08-14T18:05:00"),
        ),
        (
            "video-vp9.webm",
            MediaFormat::Webm,
            "vp9",
            "opus",
            Some("2020-03-02T08:00:00"),
        ),
        ("video-hevc.mkv", MediaFormat::Mkv, "hevc", "aac", None),
        ("video-mjpeg.avi", MediaFormat::Avi, "mjpeg", "pcm_s16le", None),
        ("video-h264-10bit.mp4", MediaFormat::Mp4, "h264", "aac", None),
    ];
    for (name, format, video, audio, time) in cases {
        let m = reader().read(&fixture(name), format).await.unwrap();
        assert_eq!((m.width, m.height), (Some(64), Some(48)), "{name}");
        assert!(
            m.duration_ms.is_some_and(|d| (900..=1100).contains(&d)),
            "{name}: {:?}",
            m.duration_ms
        );
        assert_eq!(
            (m.video_codec.as_deref(), m.audio_codec.as_deref()),
            (Some(video), Some(audio)),
            "{name}"
        );
        assert_eq!(m.capture_time.map(|t| t.local_string()).as_deref(), time, "{name}");
    }
    // The Apple creation date keeps its local offset.
    let mov = reader()
        .read(&fixture("video-h264.mov"), MediaFormat::Mov)
        .await
        .unwrap();
    assert_eq!(mov.capture_time.unwrap().offset_string(), Some("+02:00".into()));
    assert!(
        reader()
            .read(&fixture("video-truncated.mov"), MediaFormat::Mov)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn missing_tool_is_reported_not_fatal() {
    let tools = MetadataTools {
        vipsheader: "imgstow-missing-vipsheader".into(),
        ffprobe: "imgstow-missing-ffprobe".into(),
        timeout: std::time::Duration::from_secs(5),
    };
    let reader = MediaMetadataReader::new(tools);
    // JPEG headers are read in process: complete metadata without libvips.
    let m = reader
        .read(&fixture("exif-full-rot6.jpg"), MediaFormat::Jpeg)
        .await
        .unwrap();
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    assert!(m.capture_time.is_some() && m.width.is_some());
    assert_eq!(m.orientation, Some(6));
    // AVIF needs libvips: a warning, no failure.
    let m = reader.read(&fixture("photo.avif"), MediaFormat::Avif).await.unwrap();
    assert!(
        m.warnings.iter().any(|w| w.contains("not installed")),
        "{:?}",
        m.warnings
    );
    let status = reader.tools().await;
    assert!(status.iter().all(|t| !t.available));
}

/// The in-process header reader must report exactly what libvips reports, for
/// every format it handles, and fall back to libvips for mislabelled files.
#[tokio::test]
async fn in_process_headers_match_libvips() {
    if !have("vipsheader") || !have("vips") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let source = fixture("exif-full-rot6.jpg");
    let vips = |args: &[&str]| {
        let ok = std::process::Command::new("vips")
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(ok, "vips {args:?}");
    };
    let out = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    let src = source.to_str().unwrap();
    vips(&["copy", src, &format!("{}[interlace,Q=80]", out("progressive.jpg"))]);
    vips(&["copy", src, &format!("{}[Q=70]", out("lossy.webp"))]);
    vips(&["copy", src, &format!("{}[lossless]", out("lossless.webp"))]);
    vips(&["copy", src, &out("plain.png")]);
    // The libvips shipped for Windows reads GIF but does not write it.
    std::fs::copy(fixture("format-animated.gif"), dir.path().join("anim.gif")).unwrap();
    std::fs::copy(fixture("no-exif.png"), dir.path().join("really-a-png.jpg")).unwrap();

    let mut cases: Vec<(PathBuf, MediaFormat)> = [
        "exif-full-rot6.jpg",
        "exif-digitized-only.jpg",
        "exif-placeholder-date.jpg",
        "exif-south-west.jpg",
        "truncated.jpg",
    ]
    .into_iter()
    .map(|n| (fixture(n), MediaFormat::Jpeg))
    .collect();
    cases.push((fixture("no-exif.png"), MediaFormat::Png));
    for (name, format) in [
        ("progressive.jpg", MediaFormat::Jpeg),
        ("lossy.webp", MediaFormat::Webp),
        ("lossless.webp", MediaFormat::Webp),
        ("plain.png", MediaFormat::Png),
        ("anim.gif", MediaFormat::Gif),
        ("really-a-png.jpg", MediaFormat::Jpeg),
    ] {
        cases.push((dir.path().join(name), format));
    }

    for (file, format) in cases {
        let output = std::process::Command::new("vipsheader")
            .arg("-a")
            .arg(&file)
            .output()
            .unwrap();
        let expected = imgstow_metadata::probe::parse_vipsheader(&String::from_utf8_lossy(&output.stdout));
        let got = reader().read(&file, format).await.unwrap();
        if expected.width.is_none() {
            // libvips cannot read it either (truncated.jpg): no dimensions, and the
            // reader falls back to EXIF for the orientation as before.
            assert_eq!((got.width, got.height), (None, None), "{}", file.display());
            continue;
        }
        assert_eq!(
            (got.width, got.height, got.orientation),
            (expected.width, expected.height, expected.orientation),
            "{}",
            file.display()
        );
    }
}

// Files written by exiftool (tests/fixtures/generate.py): XMP over IPTC per field,
// Latin-1 IPTC, XMP in PNG, and a sidecar.
#[tokio::test]
async fn descriptive_metadata_from_xmp_iptc_and_sidecars() {
    use imgstow_metadata::descriptive;

    let (d, warnings) = descriptive::read_embedded(&fixture("xmp-iptc.jpg"), MediaFormat::Jpeg);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(d.title.as_deref(), Some("Sunset at the lake"), "XMP wins over IPTC");
    assert_eq!(d.description.as_deref(), Some("Zürich lakeside in the evening"));
    assert_eq!(d.creator.as_deref(), Some("Test Person"));
    assert_eq!(d.copyright.as_deref(), Some("CC0 1.0"));
    assert_eq!(
        d.keywords,
        ["lake", "sunset", "Places/Zürich"],
        "XMP keywords replace IPTC ones"
    );
    assert_eq!(d.rating, Some(4));

    let (latin, _) = descriptive::read_embedded(&fixture("iptc-latin1.jpg"), MediaFormat::Jpeg);
    assert_eq!(latin.description.as_deref(), Some("Café au lait"));
    assert_eq!(latin.keywords, ["Genève", "Café"]);
    assert_eq!(latin.copyright.as_deref(), Some("© Test"));
    assert_eq!(latin.title, None);

    let (png, _) = descriptive::read_embedded(&fixture("xmp.png"), MediaFormat::Png);
    assert_eq!(png.title.as_deref(), Some("PNG title"));
    assert_eq!(png.keywords, ["png keyword"]);
    assert_eq!(png.rating, Some(2));

    // No metadata at all, a broken file and a non-image: nothing, no panic.
    for (name, format) in [
        ("no-exif.png", MediaFormat::Png),
        ("truncated.jpg", MediaFormat::Jpeg),
        ("not-an-image.jpg", MediaFormat::Jpeg),
    ] {
        let (none, _) = descriptive::read_embedded(&fixture(name), format);
        assert_eq!(none, Default::default(), "{name}");
    }

    let sidecar = reader()
        .parse_sidecar(&std::fs::read(fixture("sidecar.xmp")).unwrap())
        .unwrap();
    assert_eq!(sidecar.title.as_deref(), Some("Title from the sidecar"));
    assert_eq!(sidecar.keywords, ["sidecar keyword"]);
    assert_eq!(sidecar.rating, Some(5));
    // The sidecar wins field by field; the rest comes from the file.
    let merged = d.overlay(sidecar);
    assert_eq!(merged.title.as_deref(), Some("Title from the sidecar"));
    assert_eq!(merged.creator.as_deref(), Some("Test Person"));
    assert!(reader().parse_sidecar(b"<not xml").is_err());
}

/// Format matrix (MED-01.1): the picture of exif-full-rot6.jpg in other formats.
#[tokio::test]
async fn format_matrix_reads_size_orientation_and_capture_time() {
    if !have("vipsheader") {
        return;
    }
    // (file, format, stored size, orientation still to apply, capture time read)
    let cases = [
        ("format-rot6.webp", MediaFormat::Webp, (64, 48), Some(6), true),
        ("format-rot6.tif", MediaFormat::Tiff, (64, 48), Some(6), true),
        // libheif applies the rotation while decoding.
        ("format-rot6.heic", MediaFormat::Heif, (48, 64), None, true),
        ("photo.avif", MediaFormat::Avif, (48, 64), None, true),
        ("format-16bit.tif", MediaFormat::Tiff, (30, 20), None, false),
        ("format-animated.gif", MediaFormat::Gif, (40, 30), None, false),
    ];
    for (name, format, (w, h), orientation, dated) in cases {
        let m = reader().read(&fixture(name), format).await.unwrap();
        assert_eq!((m.width, m.height), (Some(w), Some(h)), "{name}");
        assert_eq!(m.orientation.filter(|o| *o != 1), orientation, "{name}");
        assert!(m.warnings.is_empty(), "{name}: {:?}", m.warnings);
        if dated {
            let t = m.capture_time.unwrap_or_else(|| panic!("{name}: no capture time"));
            assert_eq!(t.local_string(), "2023-07-14T18:30:05", "{name}");
            assert_eq!(m.camera_make.as_deref(), Some("TestMaker"), "{name}");
            let (lat, lon) = m.gps.unwrap_or_else(|| panic!("{name}: no GPS"));
            assert!((lat - 47.3769).abs() < 1e-4 && (lon - 8.5417).abs() < 1e-4, "{name}");
        }
    }
}
