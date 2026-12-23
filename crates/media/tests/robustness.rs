//! Robustness of the video paths (VID-01.3, M3 step 6): hostile files with the
//! real FFmpeg, and fake FFmpeg/ffprobe programs that hang, crash, flood their
//! output, lie about success or report nonsense progress. Every case must end
//! in a clean error within its limit, with the child process gone and nothing
//! taken for a valid result. Tests that need the real tools skip with a notice
//! unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::video::VideoPreviewRequest;
use imgstow_application::video_export::{VideoEncoding, VideoFormat, VideoJob, VideoQuality};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{EditRecipe, MediaFormat};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

fn have_ffmpeg() -> bool {
    let present = ["ffmpeg", "ffprobe"].iter().all(|t| {
        Command::new(t)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !present {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "ffmpeg and ffprobe are required but not installed"
        );
        eprintln!("skipping: ffmpeg/ffprobe are not installed");
    }
    present
}

fn preview_request() -> VideoPreviewRequest {
    VideoPreviewRequest {
        max_edge: 320,
        duration_ms: Some(1000),
        audio: true,
    }
}

fn export_job() -> VideoJob {
    VideoJob {
        encoding: VideoEncoding {
            format: VideoFormat::WebmVp9,
            quality: VideoQuality::Small,
            max_edge: Some(320),
            keep_audio: true,
        },
        recipe: EditRecipe::default(),
        source_duration_ms: Some(1000),
        source_has_audio: true,
    }
}

/// Runs a conversion as a preview and as an export; both results.
async fn convert_both(r: &MediaRenderer, file: &Path, out: &Path) -> [AppResult<()>; 2] {
    let cancel = CancellationToken::new();
    let preview = r
        .convert_video_preview(file, &preview_request(), &out.join("p.webm"), &|_| {}, &cancel)
        .await;
    let export = r
        .export_video(file, &export_job(), &out.join("e.webm"), &|_| {}, &cancel)
        .await;
    [preview, export]
}

fn ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg {args:?}");
}

/// Files a library may contain under a video name: nothing, noise, text, a
/// photo, a playlist and a concat list naming a file outside the library, and
/// a valid video whose frames are larger than the decode limit. None may
/// produce a poster, a preview or an export, and none may take long.
#[tokio::test]
async fn hostile_files_fail_cleanly() {
    if !have_ffmpeg() {
        return;
    }
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.ts");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=64x48:rate=10",
        "-t",
        "1",
        "-c:v",
        "mpeg2video",
        "-y",
        secret.to_str().unwrap(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path();
    std::fs::write(lib.join("empty.mp4"), b"").unwrap();
    let mut state = 0x2545_f491_u32;
    let noise: Vec<u8> = (0..65_536)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    std::fs::write(lib.join("noise.mov"), noise).unwrap();
    std::fs::write(lib.join("text.mkv"), "just some text\n".repeat(100)).unwrap();
    std::fs::copy(fixture("exif-full-rot6.jpg"), lib.join("photo.mp4")).unwrap();
    std::fs::write(
        lib.join("playlist.mp4"),
        format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n{}\n#EXT-X-ENDLIST\n",
            secret.display()
        ),
    )
    .unwrap();
    std::fs::write(
        lib.join("list.avi"),
        format!("ffconcat version 1.0\nfile '{}'\n", secret.display()),
    )
    .unwrap();
    // 8200 × 8200 is above the decode limit of 8192 × 8192.
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=gray:size=8200x8200:rate=1",
        "-frames:v",
        "1",
        "-c:v",
        "mjpeg",
        "-q:v",
        "31",
        "-y",
        lib.join("oversized.avi").to_str().unwrap(),
    ]);

    let reader = MediaMetadataReader::new(MetadataTools::discover(None));
    let renderer = MediaRenderer::detect(RenderTools::discover(None)).await;
    let out = tempfile::tempdir().unwrap();
    let started = Instant::now();
    for (name, format) in [
        ("empty.mp4", MediaFormat::Mp4),
        ("noise.mov", MediaFormat::Mov),
        ("text.mkv", MediaFormat::Mkv),
        ("photo.mp4", MediaFormat::Mp4),
        ("playlist.mp4", MediaFormat::Mp4),
        ("list.avi", MediaFormat::Avi),
        ("oversized.avi", MediaFormat::Avi),
    ] {
        let file = lib.join(name);
        let before = std::fs::read(&file).unwrap();
        let probed = reader.read(&file, format).await;
        if name == "oversized.avi" {
            // The header is read; the frames are not decoded.
            let meta = probed.unwrap();
            assert_eq!((meta.width, meta.height), (Some(8200), Some(8200)));
        } else {
            assert!(matches!(probed, Err(AppError::Unsupported(_))), "{name}: {probed:?}");
        }
        let poster = out.path().join(format!("{name}.jpg"));
        let rendered = renderer.render(&file, format, 320, &poster).await;
        assert!(
            matches!(rendered, Err(AppError::Unsupported(_))),
            "{name}: {rendered:?}"
        );
        for result in convert_both(&renderer, &file, out.path()).await {
            assert!(matches!(result, Err(AppError::Unsupported(_))), "{name}: {result:?}");
        }
        assert_eq!(std::fs::read(&file).unwrap(), before, "{name} changed");
    }
    assert!(started.elapsed() < Duration::from_secs(60), "{:?}", started.elapsed());
}

/// Names FFmpeg would read as an option or a URL are opened as plain files.
#[cfg(unix)]
#[tokio::test]
async fn names_are_never_options_or_urls() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let renderer = MediaRenderer::detect(RenderTools::discover(None)).await;
    let reader = MediaMetadataReader::new(MetadataTools::discover(None));
    for name in [
        "-y.mp4",
        "-i.mp4",
        "concat:a.mp4|b.mp4",
        "pipe:0.mp4",
        "http:example.mp4",
    ] {
        let file = dir.path().join(name);
        std::fs::copy(fixture("video-rot90.mp4"), &file).unwrap();
        let meta = reader.read(&file, MediaFormat::Mp4).await.unwrap();
        assert!(meta.duration_ms.is_some(), "{name}");
        let poster = dir.path().join("poster.jpg");
        renderer.render(&file, MediaFormat::Mp4, 64, &poster).await.unwrap();
        assert!(std::fs::metadata(&poster).unwrap().len() > 0, "{name}");
        std::fs::remove_file(&poster).unwrap();
    }
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 5, "nothing written beside the originals: {names:?}");
}

/// A fake tool: a shell script that passes every call to the real tool
/// except those whose arguments contain `trigger`, where it runs `behaviour`.
#[cfg(unix)]
struct Fake {
    dir: tempfile::TempDir,
}

#[cfg(unix)]
impl Fake {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn tool(&self, name: &str, trigger: &str, behaviour: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let real = Command::new("sh")
            .args(["-c", &format!("command -v {name} || echo /nonexistent/{name}")])
            .output()
            .unwrap();
        let real = String::from_utf8_lossy(&real.stdout).trim().to_owned();
        let path = self.dir.path().join(name);
        let pid = self.pid_file();
        let script = format!(
            "#!/bin/sh\ncase \" $* \" in\n  *\" {trigger} \"*) ;;\n  *) exec '{real}' \"$@\" ;;\nesac\necho $$ > '{pid}'\n{behaviour}\n",
            pid = pid.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn pid_file(&self) -> PathBuf {
        self.dir.path().join("pid")
    }

    /// Waits until the process that ran the behaviour has ended (gone or a
    /// zombie): a killed child must not keep running.
    fn assert_ended(&self) {
        let pid = std::fs::read_to_string(self.pid_file()).expect("the fake ran");
        let pid = pid.trim();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let out = Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
            let stat = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if stat.is_empty() || stat.starts_with('Z') {
                return;
            }
            assert!(Instant::now() < deadline, "process {pid} still runs ({stat})");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    async fn renderer(&self, ffmpeg: PathBuf, timeout: Duration, conversions: Option<Duration>) -> MediaRenderer {
        MediaRenderer::detect(RenderTools {
            ffmpeg,
            timeout,
            max_conversion_time: conversions,
            ..RenderTools::discover(None)
        })
        .await
    }
}

/// A decoder that never ends is killed at the time limit: posters at the
/// tool timeout, conversions at their (here shortened) duration-based limit.
/// A cancelled conversion is killed at once. Neither is a content failure.
#[cfg(unix)]
#[tokio::test]
async fn hanging_tools_are_killed_at_the_limit_or_on_cancel() {
    let video = fixture("video-rot90.mp4");
    let out = tempfile::tempdir().unwrap();
    let hang = "echo out_time_us=100000\nexec sleep 300";

    let fake = Fake::new();
    let r = fake
        .renderer(fake.tool("ffmpeg", "-frames:v", hang), Duration::from_secs(1), None)
        .await;
    let started = Instant::now();
    let err = r
        .render(&video, MediaFormat::Mp4, 64, &out.path().join("p.jpg"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::Unavailable(m) if m.contains("did not finish")),
        "{err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    fake.assert_ended();

    let fake = Fake::new();
    let r = fake
        .renderer(
            fake.tool("ffmpeg", "-progress", hang),
            Duration::from_secs(60),
            Some(Duration::from_secs(1)),
        )
        .await;
    for result in convert_both(&r, &video, out.path()).await {
        assert!(
            matches!(&result, Err(AppError::Unavailable(m)) if m.contains("did not finish")),
            "{result:?}"
        );
        fake.assert_ended();
    }

    let fake = Fake::new();
    let r = fake
        .renderer(fake.tool("ffmpeg", "-progress", hang), Duration::from_secs(60), None)
        .await;
    let cancel = CancellationToken::new();
    let seen = Mutex::new(Vec::new());
    let target = out.path().join("c.webm");
    let request = preview_request();
    let report = |p| seen.lock().unwrap().push(p);
    let run = r.convert_video_preview(&video, &request, &target, &report, &cancel);
    let stop = async {
        while seen.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        cancel.cancel();
    };
    let started = Instant::now();
    let (result, ()) = tokio::join!(run, stop);
    assert!(
        matches!(&result, Err(AppError::Unavailable(m)) if m.contains("cancelled")),
        "{result:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    fake.assert_ended();
    assert_eq!(*seen.lock().unwrap(), [0.1]);
}

/// A decoder that crashes, or floods its output and fails, ends in a content
/// failure with a short reason; captured output stays bounded.
#[cfg(unix)]
#[tokio::test]
async fn crashing_and_flooding_tools_fail_with_a_short_reason() {
    let video = fixture("video-rot90.mp4");
    let out = tempfile::tempdir().unwrap();
    let fake = Fake::new();
    let r = fake
        .renderer(
            fake.tool("ffmpeg", "-progress", "kill -SEGV $$"),
            Duration::from_secs(60),
            None,
        )
        .await;
    for result in convert_both(&r, &video, out.path()).await {
        assert!(matches!(result, Err(AppError::Unsupported(_))), "{result:?}");
    }

    // 64 MiB of error output and a 16 MiB line without an end on stdout.
    // From a file: tr takes most of the time limit on a slow Mac.
    let block = out.path().join("block");
    std::fs::write(&block, vec![b'x'; 1 << 20]).unwrap();
    let copies = |n: usize| vec![format!("'{}'", block.display()); n].join(" ");
    let flood = format!("cat {} >&2\ncat {}\nexit 1", copies(64), copies(16));
    let fake = Fake::new();
    let r = fake
        .renderer(
            fake.tool("ffmpeg", "-progress", &flood),
            Duration::from_secs(60),
            Some(Duration::from_secs(30)),
        )
        .await;
    let started = Instant::now();
    for result in convert_both(&r, &video, out.path()).await {
        match result {
            Err(AppError::Unsupported(reason)) => assert!(reason.len() < 400, "{} bytes", reason.len()),
            other => panic!("{other:?}"),
        }
    }
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
}

/// A tool that reports success without a valid result is not believed: every
/// conversion is checked with ffprobe. Nonsense progress stays within 0–1.
#[cfg(unix)]
#[tokio::test]
async fn lying_tools_are_not_believed() {
    if !have_ffmpeg() {
        return;
    }
    let video = fixture("video-rot90.mp4");
    let out = tempfile::tempdir().unwrap();
    let lie = "for last; do :; done\n\
               echo out_time_us=99999999999999999999\n\
               echo out_time_us=-5\n\
               echo out_time_ms=abc\n\
               echo out_time_us=400000000\n\
               printf 'not a video' > \"$last\"\nexit 0";
    let fake = Fake::new();
    let r = fake
        .renderer(fake.tool("ffmpeg", "-progress", lie), Duration::from_secs(60), None)
        .await;
    let cancel = CancellationToken::new();
    let seen = Mutex::new(Vec::new());
    let preview = r
        .convert_video_preview(
            &video,
            &preview_request(),
            &out.path().join("p.webm"),
            &|p| seen.lock().unwrap().push(p),
            &cancel,
        )
        .await;
    let export = r
        .export_video(
            &video,
            &export_job(),
            &out.path().join("e.webm"),
            &|p| seen.lock().unwrap().push(p),
            &cancel,
        )
        .await;
    for result in [preview, export] {
        assert!(
            matches!(&result, Err(AppError::Unsupported(m)) if m.contains("not valid")),
            "{result:?}"
        );
    }
    let seen = seen.into_inner().unwrap();
    assert!(
        !seen.is_empty() && seen.iter().all(|p| (0.0..=1.0).contains(p)),
        "{seen:?}"
    );

    // A fake whose output is a real video, only of the wrong kind: an H.264
    // MP4 where VP9 in WebM was asked for.
    let wrong = format!(
        "for last; do :; done\ncp '{}' \"$last\"\nexit 0",
        fixture("video-rot90.mp4").display()
    );
    let fake = Fake::new();
    let r = fake
        .renderer(fake.tool("ffmpeg", "-progress", &wrong), Duration::from_secs(60), None)
        .await;
    for result in convert_both(&r, &video, out.path()).await {
        assert!(
            matches!(&result, Err(AppError::Unsupported(m)) if m.contains("not valid")),
            "{result:?}"
        );
    }
}

/// ffprobe output is untrusted too: too much of it, nesting beyond reason,
/// sizes and durations out of range all end as a content failure or an
/// unknown value, never as a crash or a huge number.
#[cfg(unix)]
#[tokio::test]
async fn hostile_probe_output_is_refused() {
    let video = fixture("video-rot90.mp4");
    let cases = [
        // 8 MiB of JSON: cut at the capture limit, so not JSON any more.
        "printf '{\"streams\":[{\"codec_type\":\"video\",\"width\":64,\"height\":48,\"x\":\"'\nhead -c 8388608 /dev/zero | tr '\\0' a\nprintf '\"}]}'",
        // Nesting far deeper than the parser accepts.
        "head -c 200000 /dev/zero | tr '\\0' '['",
        // Sizes beyond any integer type.
        "echo '{\"streams\":[{\"codec_type\":\"video\",\"width\":1e30,\"height\":-4}],\"format\":{}}'",
        // No video at all.
        "echo '{\"streams\":[{\"codec_type\":\"audio\"}],\"format\":{\"duration\":\"5\"}}'",
    ];
    for behaviour in cases {
        let fake = Fake::new();
        let reader = MediaMetadataReader::new(MetadataTools {
            ffprobe: fake.tool("ffprobe", "-show_streams", behaviour),
            ..MetadataTools::discover(None)
        });
        let result = reader.read(&video, MediaFormat::Mp4).await;
        assert!(
            matches!(result, Err(AppError::Unsupported(_))),
            "{behaviour}: {result:?}"
        );
    }
    // Durations and dimensions out of range are unknown, not huge.
    let fake = Fake::new();
    let reader = MediaMetadataReader::new(MetadataTools {
        ffprobe: fake.tool(
            "ffprobe",
            "-show_streams",
            "echo '{\"streams\":[{\"codec_type\":\"video\",\"width\":99999999999,\"height\":48,\"duration\":\"nan\"}],\"format\":{\"duration\":\"1e300\"}}'",
        ),
        ..MetadataTools::discover(None)
    });
    let meta = reader.read(&video, MediaFormat::Mp4).await.unwrap();
    assert_eq!((meta.width, meta.height, meta.duration_ms), (None, Some(48), None));
}
