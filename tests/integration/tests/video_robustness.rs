//! Robustness of videos through the whole application (VID-01.3, M3 step 6):
//! a library of hostile files is scanned, played, converted and exported
//! without a hang, a crash or a stray file; an export stuck in FFmpeg is
//! stopped at its time limit and succeeds when tried again. Originals stay
//! byte-identical. Skips with a notice when libvips/FFmpeg are missing, unless
//! IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{AssetSummary, PageStart, TimelineFilter};
use imgstow_application::ports::ThumbnailRenderer;
use imgstow_application::video::VideoPlayback;
use imgstow_application::video_export::{
    VideoEncoding, VideoExportItem, VideoExportRequest, VideoFormat, VideoQuality,
};
use imgstow_application::video_preview::VideoPreviewStatus;
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{JobId, JobStatus, LibraryId};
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

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/media")
        .join(name)
}

struct Library {
    app: App,
    id: LibraryId,
    media: tempfile::TempDir,
    data: tempfile::TempDir,
    assets: BTreeMap<String, AssetSummary>,
    originals: BTreeMap<String, Vec<u8>>,
}

impl Library {
    fn originals_unchanged(&self) {
        for (name, bytes) in &self.originals {
            assert!(
                &std::fs::read(self.media.path().join(name)).unwrap() == bytes,
                "{name} changed"
            );
        }
    }

    async fn export(&self, names: &[&str], parent: &Path) -> (imgstow_application::model::Job, PathBuf) {
        let export = self
            .app
            .start_video_export(
                self.id,
                VideoExportRequest {
                    parent: parent.to_str().unwrap().to_owned(),
                    items: names
                        .iter()
                        .map(|n| VideoExportItem {
                            asset: self.assets[*n].id,
                            variant: None,
                        })
                        .collect(),
                    encoding: VideoEncoding {
                        format: VideoFormat::WebmVp9,
                        quality: VideoQuality::Small,
                        max_edge: Some(320),
                        keep_audio: true,
                    },
                },
            )
            .await
            .unwrap();
        let job = wait_job(&self.app, export.job_id).await;
        let folder = parent.join(self.app.get_export(export.id).await.unwrap().folder);
        (job, folder)
    }
}

/// A library of `files` (name and content), scanned with `renderer`.
async fn scanned(files: Vec<(String, Vec<u8>)>, renderer: Arc<dyn ThumbnailRenderer>) -> Library {
    let media = tempfile::tempdir().unwrap();
    let mut originals = BTreeMap::new();
    for (name, bytes) in files {
        std::fs::write(media.path().join(&name), &bytes).unwrap();
        originals.insert(name, bytes);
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
    let id = app.create_library("Videos").await.unwrap().id;
    let root = app
        .add_referenced_folder(id, media.path().to_str().unwrap())
        .await
        .unwrap();
    let scan = app.start_scan(root.id).await.unwrap();
    let job = wait_job(&app, scan.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    let page = app
        .list_assets(id, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    let assets = page.items.into_iter().map(|a| (a.file_name.clone(), a)).collect();
    Library {
        app,
        id,
        media,
        data,
        assets,
        originals,
    }
}

async fn wait_job(app: &App, job: JobId) -> imgstow_application::model::Job {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let j = app.get_job(job).await.unwrap();
        if j.status.is_terminal() {
            return j;
        }
        assert!(Instant::now() < deadline, "job did not finish: {j:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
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

/// Every file in `dir` and below, relative and sorted.
fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = walk(dir)
        .iter()
        .map(|p| p.strip_prefix(dir).unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

const HOSTILE: [&str; 5] = ["empty.mp4", "noise.mov", "text.mkv", "photo.mp4", "playlist.mp4"];

fn hostile_files() -> Vec<(String, Vec<u8>)> {
    let mut state = 0x9e37_79b9_u32;
    let noise = (0..65_536)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    vec![
        ("empty.mp4".into(), Vec::new()),
        ("noise.mov".into(), noise),
        ("text.mkv".into(), "just some text\n".repeat(100).into_bytes()),
        (
            "photo.mp4".into(),
            std::fs::read(fixture("exif-full-rot6.jpg")).unwrap(),
        ),
        (
            "playlist.mp4".into(),
            b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n/etc/hostname\n#EXT-X-ENDLIST\n".to_vec(),
        ),
        ("good.mp4".into(), std::fs::read(fixture("video-rot90.mp4")).unwrap()),
    ]
}

/// Hostile files are cataloged like any other file, but none is played,
/// converted, given a poster or exported; the one good video beside them is.
/// The scan and the export end, and nothing stray is left anywhere.
#[tokio::test]
async fn a_library_of_hostile_files_fails_cleanly() {
    if !tools_present() {
        return;
    }
    let started = Instant::now();
    let renderer = Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await);
    let lib = scanned(hostile_files(), renderer).await;
    let app = &lib.app;
    assert_eq!(lib.assets.len(), 6, "every file is cataloged: {:?}", lib.assets.keys());
    for name in HOSTILE {
        let id = lib.assets[name].id;
        let info = app.get_asset(id).await.unwrap().video.expect("cataloged as a video");
        assert_eq!(info.playback, VideoPlayback::Unavailable, "{name}");
        assert!(app.playable_video(id).await.is_err(), "{name}");
        let preview = app.start_video_preview(id, true).await.unwrap();
        assert_eq!(preview.status, VideoPreviewStatus::Failed, "{name}");
        assert!(app.thumbnail(id, true).await.is_err(), "{name}");
    }
    let good = lib.assets["good.mp4"].id;
    assert!(app.thumbnail(good, true).await.is_ok());

    let out = tempfile::tempdir().unwrap();
    let mut names = HOSTILE.to_vec();
    names.push("good.mp4");
    let (job, folder) = lib.export(&names, out.path()).await;
    assert_eq!(job.status, JobStatus::CompletedWithErrors, "{job:?}");
    assert_eq!((job.added, job.warning_count), (1, 5), "{job:?}");
    let issues = app.job_issues(job.id, 10).await.unwrap();
    for name in HOSTILE {
        assert!(issues.iter().any(|i| i.message.contains(name)), "{name}: {issues:?}");
    }
    let folder_name = folder.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(listing(out.path()), [format!("{folder_name}/good.webm")]);
    let temporary: Vec<_> = walk(&lib.data.path().join("cache"))
        .into_iter()
        .filter(|p| p.to_string_lossy().contains(".tmp."))
        .collect();
    assert!(temporary.is_empty(), "{temporary:?}");
    assert_eq!(
        listing(lib.media.path()).len(),
        6,
        "nothing written beside the originals"
    );
    lib.originals_unchanged();
    assert!(started.elapsed() < Duration::from_secs(90), "{:?}", started.elapsed());
}

/// An export whose FFmpeg never ends is stopped at the time limit (shortened
/// here), named in the job's issues and leaves no partial file; tried again,
/// the same video is exported.
#[cfg(unix)]
#[tokio::test]
async fn an_export_stuck_in_ffmpeg_is_stopped_and_retried() {
    use std::os::unix::fs::PermissionsExt;
    if !tools_present() {
        return;
    }
    // FFmpeg that hangs on its first conversion and works from then on.
    let fake = tempfile::tempdir().unwrap();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v ffmpeg"])
        .output()
        .unwrap();
    let real = String::from_utf8_lossy(&real.stdout).trim().to_owned();
    let marker = fake.path().join("hung");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in\n  *\" -progress \"*) ;;\n  *) exec '{real}' \"$@\" ;;\nesac\n\
         if [ ! -e '{m}' ]; then\n  echo $$ > '{m}'\n  echo out_time_us=100000\n  exec sleep 300\nfi\n\
         exec '{real}' \"$@\"\n",
        m = marker.display()
    );
    let ffmpeg = fake.path().join("ffmpeg");
    std::fs::write(&ffmpeg, script).unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
    let renderer = Arc::new(
        MediaRenderer::detect(RenderTools {
            ffmpeg,
            max_conversion_time: Some(Duration::from_secs(2)),
            ..RenderTools::discover(None)
        })
        .await,
    );
    let files = vec![("clip.mov".to_owned(), std::fs::read(fixture("video-h264.mov")).unwrap())];
    let lib = scanned(files, renderer).await;

    let out = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let (job, _) = lib.export(&["clip.mov"], out.path()).await;
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
    assert_eq!(job.status, JobStatus::CompletedWithErrors, "{job:?}");
    assert_eq!((job.added, job.warning_count), (0, 1), "{job:?}");
    let issues = lib.app.job_issues(job.id, 10).await.unwrap();
    assert!(issues[0].message.contains("did not finish"), "{issues:?}");
    assert!(
        listing(out.path()).is_empty(),
        "no partial file: {:?}",
        listing(out.path())
    );
    // The hung FFmpeg is gone.
    let pid = std::fs::read_to_string(&marker).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ps = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", pid.trim()])
            .output()
            .unwrap();
        let stat = String::from_utf8_lossy(&ps.stdout).trim().to_owned();
        if stat.is_empty() || stat.starts_with('Z') {
            break;
        }
        assert!(Instant::now() < deadline, "FFmpeg {pid} still runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let (job, folder) = lib.export(&["clip.mov"], out.path()).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert!(folder.join("clip.webm").is_file());
    lib.originals_unchanged();
}
