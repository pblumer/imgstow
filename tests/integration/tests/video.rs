//! Videos with every real adapter (M3): the format matrix is scanned, and each
//! video is played from its original or marked for a converted preview.
//! Originals stay byte-identical. Skips with a notice when libvips/FFmpeg are
//! missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{AssetSummary, PageStart, TimelineFilter};
use imgstow_application::ports::ThumbnailRenderer;
use imgstow_application::video::{VideoPlayback, VideoPreviewRequest};
use imgstow_application::video_preview::{VideoPreviewState, VideoPreviewStatus};
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{JobStatus, MediaFormat};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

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
    data: tempfile::TempDir,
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
    let renderer = Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await);
    scanned_with(names, renderer).await
}

async fn scanned_with(names: &[&str], renderer: Arc<dyn ThumbnailRenderer>) -> Library {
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
        renderer,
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
        data,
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

async fn wait_for(app: &App, asset: imgstow_domain::AssetId, status: VideoPreviewStatus) -> VideoPreviewState {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let state = app.video_preview(asset).await.unwrap();
        if state.status == status {
            return state;
        }
        assert!(Instant::now() < deadline, "still {state:?}, waiting for {status:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_until(
    app: &App,
    asset: imgstow_domain::AssetId,
    done: impl Fn(&VideoPreviewState) -> bool,
) -> VideoPreviewState {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let state = app.video_preview(asset).await.unwrap();
        if done(&state) {
            return state;
        }
        assert!(Instant::now() < deadline, "still {state:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// VID-01.1: videos browsers cannot play get a WebM preview in the cache; a
/// file that is no video gets a reason instead of a conversion.
#[tokio::test]
async fn converted_previews_play_what_browsers_cannot() {
    if !tools_present() {
        return;
    }
    let lib = scanned(&[
        "video-hevc.mkv",
        "video-mjpeg.avi",
        "video-h264-10bit.mp4",
        "video-truncated.mov",
    ])
    .await;
    for name in ["video-hevc.mkv", "video-mjpeg.avi", "video-h264-10bit.mp4"] {
        let id = lib.assets[name].id;
        assert_eq!(
            lib.app.video_preview(id).await.unwrap().status,
            VideoPreviewStatus::Missing,
            "{name}"
        );
        assert!(
            lib.app.video_preview_file(id).await.is_err(),
            "{name}: nothing to stream yet"
        );
        let started = lib.app.start_video_preview(id, false).await.unwrap();
        assert!(
            matches!(
                started.status,
                VideoPreviewStatus::Queued | VideoPreviewStatus::Converting | VideoPreviewStatus::Ready
            ),
            "{name}: {started:?}"
        );
        wait_for(&lib.app, id, VideoPreviewStatus::Ready).await;
        let file = lib.app.video_preview_file(id).await.unwrap();
        assert_eq!(file.content_type, "video/webm");
        assert!(file.path.starts_with(lib.data.path().join("cache")), "{name}");
        let head = std::fs::read(&file.path).unwrap();
        assert_eq!(&head[..4], b"\x1a\x45\xdf\xa3", "{name}: a Matroska/WebM file");
        // Asking again changes nothing.
        let again = lib.app.start_video_preview(id, false).await.unwrap();
        assert_eq!(again.status, VideoPreviewStatus::Ready, "{name}");
    }
    let broken = lib.assets["video-truncated.mov"].id;
    let state = lib.app.start_video_preview(broken, true).await.unwrap();
    assert_eq!(state.status, VideoPreviewStatus::Failed);
    assert!(state.error.unwrap().contains("could not be read"));
    lib.originals_unchanged();
}

/// The real renderer, except that conversions wait for the test: they report
/// progress, run one at a time, end when cancelled, and fail on request.
struct GatedRenderer {
    real: MediaRenderer,
    release: tokio::sync::Semaphore,
    running: std::sync::atomic::AtomicUsize,
    most_at_once: std::sync::atomic::AtomicUsize,
    calls: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl ThumbnailRenderer for GatedRenderer {
    fn generator(&self) -> String {
        self.real.generator()
    }
    async fn render(&self, file: &Path, format: MediaFormat, edge: u32, output: &Path) -> AppResult<()> {
        self.real.render(file, format, edge, output).await
    }
    fn video_decoders(&self) -> Option<std::collections::BTreeSet<String>> {
        self.real.video_decoders()
    }
    async fn convert_video_preview(
        &self,
        file: &Path,
        _request: &VideoPreviewRequest,
        output: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        use std::sync::atomic::Ordering::SeqCst;
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        self.calls.lock().unwrap().push(name.clone());
        let now = self.running.fetch_add(1, SeqCst) + 1;
        self.most_at_once.fetch_max(now, SeqCst);
        progress(0.25);
        let outcome = tokio::select! {
            permit = self.release.acquire() => {
                permit.unwrap().forget();
                if name.ends_with(".avi") {
                    Err(AppError::Unsupported("ffmpeg failed: broken stream".into()))
                } else if name.ends_with(".mkv") && self.calls.lock().unwrap().iter().filter(|c| **c == name).count() == 1 {
                    Err(AppError::Unavailable("ffmpeg did not finish within 120 s".into()))
                } else {
                    tokio::fs::write(output, b"\x1a\x45\xdf\xa3webm").await.map_err(AppError::internal)
                }
            }
            () = cancel.cancelled() => Err(AppError::Unavailable("ffmpeg was cancelled".into())),
        };
        self.running.fetch_sub(1, SeqCst);
        outcome
    }
    fn video_encoders(&self) -> Option<std::collections::BTreeSet<String>> {
        self.real.video_encoders()
    }
    /// Writes a part of the file, reports half way and waits for a release
    /// or a cancel.
    async fn export_video(
        &self,
        _file: &Path,
        _job: &imgstow_application::video_export::VideoJob,
        output: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        tokio::fs::write(output, b"partial").await.map_err(AppError::internal)?;
        progress(0.5);
        tokio::select! {
            permit = self.release.acquire() => {
                permit.unwrap().forget();
                Ok(())
            }
            () = cancel.cancelled() => Err(AppError::Unavailable("ffmpeg was cancelled".into())),
        }
    }
    async fn tools(&self) -> Vec<imgstow_application::model::ToolStatus> {
        self.real.tools().await
    }
}

/// VID-01.3: conversions wait their turn, report progress, can be cancelled
/// while queued or running, time limits are shown but not remembered, content
/// failures are remembered until a retry. Nothing touches the originals.
#[tokio::test]
async fn conversions_queue_cancel_fail_and_retry() {
    use std::sync::atomic::Ordering::SeqCst;
    if !tools_present() {
        return;
    }
    let gated = Arc::new(GatedRenderer {
        real: MediaRenderer::detect(RenderTools::discover(None)).await,
        release: tokio::sync::Semaphore::new(0),
        running: Default::default(),
        most_at_once: Default::default(),
        calls: Default::default(),
    });
    let lib = scanned_with(
        &["video-hevc.mkv", "video-mjpeg.avi", "video-h264-10bit.mp4"],
        gated.clone(),
    )
    .await;
    let app = lib.app.clone();
    let (mkv, avi, mp4) = (
        lib.assets["video-hevc.mkv"].id,
        lib.assets["video-mjpeg.avi"].id,
        lib.assets["video-h264-10bit.mp4"].id,
    );

    // The first conversion runs, the others wait.
    app.start_video_preview(mkv, false).await.unwrap();
    // The renderer reports its first progress just after the conversion starts.
    let running = wait_until(&app, mkv, |s| {
        s.status == VideoPreviewStatus::Converting && s.progress.is_some()
    })
    .await;
    assert_eq!(running.progress, Some(0.25));
    assert_eq!(
        app.start_video_preview(avi, false).await.unwrap().status,
        VideoPreviewStatus::Queued
    );
    assert_eq!(
        app.start_video_preview(mp4, false).await.unwrap().status,
        VideoPreviewStatus::Queued
    );
    // Starting again while it runs starts nothing new.
    assert_eq!(
        app.start_video_preview(mkv, false).await.unwrap().status,
        VideoPreviewStatus::Converting
    );

    // Cancelling a queued conversion: it never reaches FFmpeg.
    app.cancel_video_preview(mp4).await.unwrap();
    wait_for(&app, mp4, VideoPreviewStatus::Missing).await;

    // The time limit of the first attempt is shown, not remembered.
    gated.release.add_permits(1);
    let failed = wait_for(&app, mkv, VideoPreviewStatus::Failed).await;
    assert!(failed.error.unwrap().contains("did not finish"));
    // The AVI is next; its content failure is remembered.
    wait_for(&app, avi, VideoPreviewStatus::Converting).await;
    gated.release.add_permits(1);
    let failed = wait_for(&app, avi, VideoPreviewStatus::Failed).await;
    assert!(failed.error.unwrap().contains("broken stream"));
    assert_eq!(
        app.start_video_preview(avi, false).await.unwrap().status,
        VideoPreviewStatus::Failed
    );
    // The time limit is shown until the next attempt; it is not in the catalog.
    assert_eq!(
        app.start_video_preview(mkv, false).await.unwrap().status,
        VideoPreviewStatus::Failed
    );
    app.cancel_video_preview(mkv).await.unwrap();
    assert_eq!(
        app.video_preview(mkv).await.unwrap().status,
        VideoPreviewStatus::Missing
    );
    // The AVI's content failure is: clearing the passing state changes nothing.
    app.cancel_video_preview(avi).await.unwrap();
    assert_eq!(app.video_preview(avi).await.unwrap().status, VideoPreviewStatus::Failed);

    // A retry runs again; the second MKV attempt succeeds.
    app.start_video_preview(mkv, true).await.unwrap();
    wait_for(&app, mkv, VideoPreviewStatus::Converting).await;
    gated.release.add_permits(1);
    wait_for(&app, mkv, VideoPreviewStatus::Ready).await;
    assert_eq!(app.video_preview_file(mkv).await.unwrap().content_type, "video/webm");

    // Cancelling a running conversion stops it and keeps nothing.
    app.start_video_preview(mp4, false).await.unwrap();
    wait_for(&app, mp4, VideoPreviewStatus::Converting).await;
    app.cancel_video_preview(mp4).await.unwrap();
    wait_for(&app, mp4, VideoPreviewStatus::Missing).await;
    assert!(app.video_preview_file(mp4).await.is_err());

    // A remembered failure runs again on a retry.
    app.start_video_preview(avi, true).await.unwrap();
    wait_for(&app, avi, VideoPreviewStatus::Converting).await;
    gated.release.add_permits(1);
    wait_for(&app, avi, VideoPreviewStatus::Failed).await;

    assert_eq!(gated.most_at_once.load(SeqCst), 1, "one conversion at a time");
    assert_eq!(
        *gated.calls.lock().unwrap(),
        [
            "video-hevc.mkv",
            "video-mjpeg.avi",
            "video-hevc.mkv",
            "video-h264-10bit.mp4",
            "video-mjpeg.avi"
        ]
    );
    // Conversions leave no temporary files (thumbnails may still be rendering
    // in the background; theirs are `.tmp.jpg`).
    let leftovers: Vec<_> = walk(&lib.data.path().join("cache"))
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".tmp.webm"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    lib.originals_unchanged();
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// VID-01.2 with CAT-06: a video's edit is a versioned recipe (trim, sound,
/// quarter turns, flips) with undo and redo; photo edits are refused for
/// videos and video edits for photos; the edited poster is turned and taken
/// from the clip. The original stays byte-identical.
#[tokio::test]
async fn video_edits_are_versioned_recipes() {
    use imgstow_application::edit::EditStep;
    use imgstow_domain::{EditRecipe, VideoEdit};
    if !tools_present() {
        return;
    }
    let lib = scanned(&["video-hevc.mkv", "exif-full-rot6.jpg"]).await;
    let video = lib.assets["video-hevc.mkv"].id;
    let photo = lib.assets["exif-full-rot6.jpg"].id;
    let app = &lib.app;

    let mut trimmed = EditRecipe {
        video: VideoEdit {
            trim_start_ms: 300,
            trim_end_ms: Some(800),
            mute: true,
        },
        ..EditRecipe::default()
    };
    trimmed.geometry.quarter_turns = 1;
    let variant = app.create_edit_variant(video, "Clip", Some(&trimmed)).await.unwrap();
    assert!(variant.edited);
    assert_eq!(variant.recipe, trimmed);

    // Refused: photo edits on a video, a clip beyond the end, video edits on a photo.
    let mut graded = trimmed.clone();
    graded.light.exposure = 1.0;
    let err = app.save_edit(variant.id, variant.revision, &graded).await.unwrap_err();
    assert!(
        matches!(err, AppError::InvalidInput(ref m) if m.contains("photos")),
        "{err:?}"
    );
    let mut long = trimmed.clone();
    long.video.trim_end_ms = Some(5_000);
    let err = app.save_edit(variant.id, variant.revision, &long).await.unwrap_err();
    assert!(
        matches!(err, AppError::InvalidInput(ref m) if m.contains("within the video")),
        "{err:?}"
    );
    let err = app
        .create_edit_variant(photo, "Clip", Some(&trimmed))
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::InvalidInput(ref m) if m.contains("only videos")),
        "{err:?}"
    );

    // A second revision, undo and redo.
    let mut flipped = trimmed.clone();
    flipped.geometry.flip_horizontal = true;
    flipped.video.mute = false;
    let saved = app.save_edit(variant.id, variant.revision, &flipped).await.unwrap();
    assert_eq!((saved.head, saved.latest), (2, 2));
    let back = app.step_edit(saved.id, saved.revision, EditStep::Undo).await.unwrap();
    assert_eq!(back.recipe, trimmed);
    let again = app.step_edit(back.id, back.revision, EditStep::Redo).await.unwrap();
    assert_eq!(again.recipe, flipped);

    // The grid shows the edit: the 64×48 video turned a quarter.
    let library = app.get_asset(video).await.unwrap().library_id;
    let summary = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap()
        .items
        .into_iter()
        .find(|a| a.id == video)
        .unwrap();
    assert!(summary.edit.is_some(), "the summary carries the edit token");
    let thumb = app.thumbnail(video, false).await.unwrap();
    let size = std::process::Command::new("vipsheader")
        .args(["-f", "width"])
        .arg(&thumb)
        .output()
        .unwrap();
    let height = std::process::Command::new("vipsheader")
        .args(["-f", "height"])
        .arg(&thumb)
        .output()
        .unwrap();
    assert_eq!(
        (
            String::from_utf8_lossy(&size.stdout).trim().to_owned(),
            String::from_utf8_lossy(&height.stdout).trim().to_owned()
        ),
        ("48".to_owned(), "64".to_owned()),
        "turned a quarter"
    );
    let plain = app.thumbnail(video, true).await.unwrap();
    assert_ne!(plain, thumb, "the unedited poster is kept apart");
    lib.originals_unchanged();
}

async fn wait_job(app: &App, job: imgstow_domain::JobId) -> imgstow_application::model::Job {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let j = app.get_job(job).await.unwrap();
        if j.status.is_terminal() {
            return j;
        }
        assert!(Instant::now() < deadline, "job did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn ffprobe_streams(file: &Path) -> Vec<(String, u64, u64)> {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| {
            let mut parts = l.split(',');
            let codec = parts.next().unwrap_or_default().to_owned();
            let w = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let h = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            (codec, w, h)
        })
        .collect()
}

/// VID-01.2 and VID-01.3: an export job converts each video with its edit
/// into the chosen format, checks every file, lists the ones it could not
/// convert and leaves the originals untouched; photos are left out.
#[tokio::test]
async fn video_exports_convert_with_the_edit_and_list_failures() {
    use imgstow_application::video_export::{
        VideoEncoding, VideoExportItem, VideoExportRequest, VideoFormat, VideoQuality,
    };
    use imgstow_domain::EditRecipe;
    if !tools_present() {
        return;
    }
    let lib = scanned(&[
        "video-hevc.mkv",
        "video-mjpeg.avi",
        "video-truncated.mov",
        "exif-full-rot6.jpg",
    ])
    .await;
    let app = &lib.app;
    let formats = app.video_formats();
    assert!(
        formats.iter().any(|f| f.format == VideoFormat::WebmVp9 && f.available),
        "{formats:?}"
    );
    let mkv = lib.assets["video-hevc.mkv"].id;
    let mut recipe = EditRecipe::default();
    recipe.video.trim_start_ms = 250;
    recipe.video.trim_end_ms = Some(750);
    recipe.video.mute = true;
    recipe.geometry.quarter_turns = 3;
    app.create_edit_variant(mkv, "Clip", Some(&recipe)).await.unwrap();

    let out = tempfile::tempdir().unwrap();
    let library = app.get_asset(mkv).await.unwrap().library_id;
    let items: Vec<VideoExportItem> = [
        "video-hevc.mkv",
        "video-mjpeg.avi",
        "video-truncated.mov",
        "exif-full-rot6.jpg",
    ]
    .iter()
    .map(|n| VideoExportItem {
        asset: lib.assets[*n].id,
        variant: None,
    })
    .collect();
    let export = app
        .start_video_export(
            library,
            VideoExportRequest {
                parent: out.path().to_str().unwrap().to_owned(),
                items,
                encoding: VideoEncoding {
                    format: VideoFormat::WebmVp9,
                    quality: VideoQuality::Small,
                    max_edge: None,
                    keep_audio: true,
                },
            },
        )
        .await
        .unwrap();
    let job = wait_job(app, export.job_id).await;
    assert_eq!(job.status, JobStatus::CompletedWithErrors, "{job:?}");
    assert_eq!((job.added, job.warning_count), (2, 2), "{job:?}");
    assert_eq!(job.processed, job.discovered, "progress reaches the end");
    let issues = app.job_issues(job.id, 10).await.unwrap();
    let reasons: Vec<&str> = issues.iter().map(|i| i.message.as_str()).collect();
    assert!(reasons.iter().any(|r| r.contains("video-truncated.mov")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.contains("is a photo")), "{reasons:?}");

    let export = app.get_export(export.id).await.unwrap();
    let folder = out.path().join(&export.folder);
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["video-hevc.webm", "video-mjpeg.webm"]);
    // The edit is applied: turned, no sound; the unedited AVI keeps its sound.
    assert_eq!(
        ffprobe_streams(&folder.join("video-hevc.webm")),
        [("vp9".to_owned(), 48, 64)]
    );
    let avi = ffprobe_streams(&folder.join("video-mjpeg.webm"));
    assert_eq!(avi.len(), 2, "{avi:?}");
    assert_eq!(avi[1].0, "opus");
    lib.originals_unchanged();
}

/// VID-01.3: a running video export reports progress within a video and,
/// when cancelled, stops the conversion and keeps nothing.
#[tokio::test]
async fn video_exports_report_progress_and_keep_nothing_when_cancelled() {
    use imgstow_application::model::ExportStatus;
    use imgstow_application::video_export::{
        PROGRESS_PER_VIDEO, VideoEncoding, VideoExportItem, VideoExportRequest, VideoFormat, VideoQuality,
    };
    if !tools_present() {
        return;
    }
    let gated = Arc::new(GatedRenderer {
        real: MediaRenderer::detect(RenderTools::discover(None)).await,
        release: tokio::sync::Semaphore::new(0),
        running: Default::default(),
        most_at_once: Default::default(),
        calls: Default::default(),
    });
    let lib = scanned_with(&["video-hevc.mkv", "video-mjpeg.avi"], gated.clone()).await;
    let app = &lib.app;
    let mkv = lib.assets["video-hevc.mkv"].id;
    let library = app.get_asset(mkv).await.unwrap().library_id;
    let out = tempfile::tempdir().unwrap();
    let export = app
        .start_video_export(
            library,
            VideoExportRequest {
                parent: out.path().to_str().unwrap().to_owned(),
                items: ["video-hevc.mkv", "video-mjpeg.avi"]
                    .iter()
                    .map(|n| VideoExportItem {
                        asset: lib.assets[*n].id,
                        variant: None,
                    })
                    .collect(),
                encoding: VideoEncoding {
                    format: VideoFormat::WebmVp9,
                    quality: VideoQuality::Medium,
                    max_edge: None,
                    keep_audio: true,
                },
            },
        )
        .await
        .unwrap();
    // Half of the first video: a quarter of the whole export.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let job = app.get_job(export.job_id).await.unwrap();
        assert_eq!(job.discovered, 2 * PROGRESS_PER_VIDEO);
        if job.processed == PROGRESS_PER_VIDEO / 2 {
            break;
        }
        assert!(Instant::now() < deadline, "no progress within the video: {job:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // A second export of the library waits for this one.
    let busy = app
        .start_video_export(
            library,
            VideoExportRequest {
                parent: out.path().to_str().unwrap().to_owned(),
                items: vec![VideoExportItem {
                    asset: mkv,
                    variant: None,
                }],
                encoding: VideoEncoding {
                    format: VideoFormat::WebmVp9,
                    quality: VideoQuality::Medium,
                    max_edge: None,
                    keep_audio: true,
                },
            },
        )
        .await;
    assert!(matches!(busy, Err(AppError::Conflict(_))), "{busy:?}");

    app.cancel_job(export.job_id).await.unwrap();
    let job = wait_job(app, export.job_id).await;
    assert_eq!(job.status, JobStatus::Cancelled, "{job:?}");
    assert_eq!(job.warning_count, 0, "a cancel is not a failure");
    assert_eq!(app.get_export(export.id).await.unwrap().status, ExportStatus::Cancelled);
    let left: Vec<_> = std::fs::read_dir(out.path()).unwrap().collect();
    assert!(left.is_empty(), "nothing is kept: {left:?}");
    lib.originals_unchanged();
}

/// MED-01.3 (ADR 0045): a Live Photo's photo and video are one medium, a
/// Motion Photo's video is taken out of the JPEG into the cache, the video
/// follows its photo into the trash and back, and the pair dissolves when the
/// photo is gone. The files are only read.
#[tokio::test]
async fn live_and_motion_photos_are_one_medium() {
    use imgstow_application::model::MotionKind;
    if !tools_present() {
        return;
    }
    let lib = scanned(&["live-photo.jpg", "live-photo.mov", "motion-photo.jpg", "video-h264.mov"]).await;
    let app = &lib.app;
    let names: Vec<&str> = lib.assets.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        ["live-photo.jpg", "motion-photo.jpg", "video-h264.mov"],
        "the Live video is left out"
    );
    let library = app.get_asset(lib.assets["live-photo.jpg"].id).await.unwrap().library_id;
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    assert_eq!(page.total, Some(3), "the day counts leave it out too");
    let live = &lib.assets["live-photo.jpg"];
    assert_eq!(live.motion, Some(MotionKind::Live));
    assert_eq!(lib.assets["motion-photo.jpg"].motion, Some(MotionKind::Embedded));
    assert_eq!(lib.assets["video-h264.mov"].motion, None);

    // The Live video is an asset of its own, played like any video.
    let detail = app.get_asset(live.id).await.unwrap();
    let video = detail.live_video.expect("paired video");
    let video_detail = app.get_asset(video).await.unwrap();
    assert_eq!(video_detail.summary.file_name, "live-photo.mov");
    assert_eq!(
        video_detail.video.as_ref().map(|v| v.playback),
        Some(VideoPlayback::Original)
    );

    // The Motion Photo's video: an MP4 the browser plays, cached once.
    let motion = app.motion_video_file(lib.assets["motion-photo.jpg"].id).await.unwrap();
    assert_eq!(motion.content_type, "video/mp4");
    assert!(motion.path.starts_with(lib.data.path()), "served from the cache");
    let bytes = std::fs::read(&motion.path).unwrap();
    assert_eq!(bytes.len() as u64, motion.size);
    assert_eq!(&bytes[4..8], b"ftyp");
    let probed = ffprobe_streams(&motion.path);
    assert_eq!(probed, [("h264".to_owned(), 64, 48)]);
    assert!(matches!(
        app.motion_video_file(live.id).await,
        Err(AppError::NotFound(_))
    ));

    // The video goes into the trash with its photo and comes back with it.
    app.trash_assets(library, vec![live.id]).await.unwrap();
    assert!(app.get_asset(video).await.unwrap().summary.trashed_at.is_some());
    app.restore_assets(library, vec![live.id]).await.unwrap();
    assert!(app.get_asset(video).await.unwrap().summary.trashed_at.is_none());
    lib.originals_unchanged();

    // Without its photo the video is a video of its own again.
    std::fs::remove_file(lib.media.path().join("live-photo.jpg")).unwrap();
    let root = detail.locations[0].storage_root_id;
    let job = app.start_scan(root).await.unwrap();
    let job = wait_job(app, job.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    assert!(page.items.iter().any(|a| a.id == video), "the video is listed again");
    assert_eq!(app.get_asset(live.id).await.unwrap().summary.motion, None);
}
