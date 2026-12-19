//! Descriptive metadata (XMP, IPTC-IIM, XMP sidecars) through a real scan with
//! the real metadata reader, catalog and file system (LIB-04.1, ADR 0021).
//! None of it needs libvips: JPEG and PNG headers are read in process.

use async_trait::async_trait;
use imgstow_application::model::{AssetDetail, Job, PageStart, TimelineFilter, ToolStatus};
use imgstow_application::ports::ThumbnailRenderer;
use imgstow_application::{App, AppConfig, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{Flag, JobStatus, LibraryId, MediaFormat, SearchTerms, StorageRootId};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

struct NoRenderer;

#[async_trait]
impl ThumbnailRenderer for NoRenderer {
    fn generator(&self) -> String {
        "none 1".into()
    }
    async fn render(&self, _file: &Path, _format: MediaFormat, _edge: u32, _output: &Path) -> AppResult<()> {
        Err(imgstow_application::AppError::Unavailable(
            "no renderer in this test".into(),
        ))
    }
    async fn tools(&self) -> Vec<ToolStatus> {
        Vec::new()
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/media")
        .join(name)
}

fn put(media: &Path, fixture_name: &str, rel: &str) {
    let target = media.join(rel);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::copy(fixture(fixture_name), target).unwrap();
}

/// path -> (bytes, mtime) of every file below `dir`.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let meta = fs::symlink_metadata(e.path()).unwrap();
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                out.insert(e.path(), (fs::read(e.path()).unwrap(), meta.modified().unwrap()));
            }
        }
    }
    out
}

struct Env {
    _data: tempfile::TempDir,
    _parent: tempfile::TempDir,
    media: PathBuf,
    app: App,
    library: LibraryId,
    root: StorageRootId,
}

async fn env() -> Env {
    let data = tempfile::tempdir().unwrap();
    let parent = tempfile::tempdir().unwrap();
    let media = parent.path().join("photos");
    // Embedded XMP + IPTC, no sidecar.
    put(&media, "xmp-iptc.jpg", "a/one.jpg");
    // No embedded metadata; Lightroom-style sidecar `<stem>.xmp`.
    put(&media, "no-exif.png", "a/two.png");
    put(&media, "sidecar.xmp", "a/two.xmp");
    // IPTC only (Latin-1); darktable-style sidecar `<name>.xmp`.
    put(&media, "iptc-latin1.jpg", "b/three.jpg");
    put(&media, "sidecar.xmp", "b/three.jpg.xmp");
    // A sidecar without a medium is not cataloged.
    put(&media, "sidecar.xmp", "b/orphan.xmp");
    let app = App::new(
        Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap()),
        Arc::new(FilesystemStorage::new()),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(NoRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 1,
            scan_concurrency: 2,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let library = app.create_library("Test").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.to_str().unwrap())
        .await
        .unwrap()
        .id;
    Env {
        _data: data,
        _parent: parent,
        media,
        app,
        library,
        root,
    }
}

async fn scan(env: &Env) -> Job {
    let job = env.app.start_scan(env.root).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = env.app.get_job(job.id).await.unwrap();
        if current.status.is_terminal() {
            return current;
        }
        assert!(Instant::now() < deadline, "scan did not finish: {current:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn search(env: &Env, text: &str) -> Vec<String> {
    let filter = TimelineFilter {
        search: Some(SearchTerms::parse(text).unwrap()),
        ..TimelineFilter::default()
    };
    let page = env
        .app
        .list_assets(env.library, filter, PageStart::Beginning, 100)
        .await
        .unwrap();
    let mut names: Vec<String> = page.items.into_iter().map(|a| a.file_name).collect();
    names.sort();
    names
}

async fn detail(env: &Env, file_name: &str) -> AssetDetail {
    let page = env
        .app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 100)
        .await
        .unwrap();
    let asset = page.items.iter().find(|a| a.file_name == file_name).unwrap();
    env.app.get_asset(asset.id).await.unwrap()
}

/// Replaces a file's content and gives it a different modification time, so a
/// scan sees the change even when the size happens to be equal.
fn rewrite(path: &Path, content: &[u8]) {
    fs::write(path, content).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        .unwrap();
}

#[tokio::test]
async fn xmp_iptc_and_sidecars_are_read_searched_and_kept_current() {
    let env = env().await;
    let before = snapshot(&env.media);
    let first = scan(&env).await;
    assert_eq!(first.status, JobStatus::Succeeded, "{first:?}");
    assert_eq!(first.added, 3, "the orphan sidecar is not a medium");
    assert_eq!(snapshot(&env.media), before, "scans never write next to the media");

    let one = detail(&env, "one.jpg").await;
    assert_eq!(one.title.as_deref(), Some("Sunset at the lake"));
    assert_eq!(one.creator.as_deref(), Some("Test Person"));
    assert_eq!(one.keywords, ["lake", "sunset", "Places/Zürich"]);
    assert_eq!(one.file_rating, Some(4));
    assert_eq!(one.summary.rating, 4, "the file's rating is taken over the first time");
    assert_eq!(one.locations[0].sidecar_path, None);

    let two = detail(&env, "two.png").await;
    assert_eq!(two.title.as_deref(), Some("Title from the sidecar"));
    assert_eq!(two.summary.rating, 5);
    assert_eq!(two.locations[0].sidecar_path.as_deref(), Some("a/two.xmp"));

    let three = detail(&env, "three.jpg").await;
    assert_eq!(three.title.as_deref(), Some("Title from the sidecar"));
    assert_eq!(
        three.description.as_deref(),
        Some("Café au lait"),
        "IPTC fills what the sidecar lacks"
    );
    assert_eq!(three.keywords, ["sidecar keyword"]);
    assert_eq!(three.locations[0].sidecar_path.as_deref(), Some("b/three.jpg.xmp"));

    assert_eq!(search(&env, "lakeside").await, ["one.jpg"]);
    assert_eq!(
        search(&env, "zurich").await,
        ["one.jpg"],
        "keywords, accent-insensitive"
    );
    assert_eq!(search(&env, "sidecar keyword").await, ["three.jpg", "two.png"]);
    assert_eq!(search(&env, "cafe au lait").await, ["three.jpg"]);

    // A rescan with nothing changed reads nothing again.
    let unchanged = scan(&env).await;
    assert_eq!((unchanged.unchanged, unchanged.updated, unchanged.added), (3, 0, 0));

    // The sidecar changes: metadata is read again, the file counts as unchanged,
    // and the catalog's own rating stays.
    let edited = fs::read_to_string(env.media.join("a/two.xmp"))
        .unwrap()
        .replace("Title from the sidecar", "Edited in Lightroom")
        .replace("<xmp:Rating>5</xmp:Rating>", "<xmp:Rating>-1</xmp:Rating>");
    rewrite(&env.media.join("a/two.xmp"), edited.as_bytes());
    // The sidecar of three.jpg is removed: back to what the file itself says.
    fs::remove_file(env.media.join("b/three.jpg.xmp")).unwrap();
    let second = scan(&env).await;
    assert_eq!(second.status, JobStatus::Succeeded, "{second:?}");
    assert_eq!((second.unchanged, second.updated, second.added), (3, 0, 0));

    let two = detail(&env, "two.png").await;
    assert_eq!(two.title.as_deref(), Some("Edited in Lightroom"));
    assert_eq!(two.file_rating, Some(-1));
    assert_eq!(
        (two.summary.rating, two.summary.flag),
        (5, Flag::None),
        "imgstow's marks are not overwritten"
    );
    let three = detail(&env, "three.jpg").await;
    assert_eq!(three.title, None);
    assert_eq!(three.keywords, ["Genève", "Café"]);
    assert_eq!(three.locations[0].sidecar_path, None);
    assert_eq!(search(&env, "edited lightroom").await, ["two.png"]);
    assert_eq!(
        search(&env, "sidecar keyword").await,
        ["two.png"],
        "three.jpg lost its sidecar"
    );

    // A rejected rating in a file seen for the first time becomes a reject flag.
    let rejected = fs::read_to_string(fixture("sidecar.xmp"))
        .unwrap()
        .replace("<xmp:Rating>5</xmp:Rating>", "<xmp:Rating>-1</xmp:Rating>");
    put(&env.media, "exif-south-west.jpg", "c/four.jpg");
    fs::write(env.media.join("c/four.xmp"), rejected).unwrap();
    assert_eq!(scan(&env).await.added, 1);
    let four = detail(&env, "four.jpg").await;
    assert_eq!((four.summary.rating, four.summary.flag), (0, Flag::Reject));
}

#[tokio::test]
async fn a_broken_or_oversized_sidecar_is_a_warning_not_a_failure() {
    let env = env().await;
    fs::write(env.media.join("a/two.xmp"), b"<x:xmpmeta><unclosed").unwrap();
    fs::write(
        env.media.join("b/three.jpg.xmp"),
        vec![b' '; (imgstow_application::ports::MAX_SIDECAR_BYTES + 1) as usize],
    )
    .unwrap();
    let job = scan(&env).await;
    assert_eq!(job.added, 3);
    assert_eq!(job.warning_count, 2, "{job:?}");
    let issues = env.app.job_issues(job.id, 100).await.unwrap();
    assert!(issues.iter().all(|i| i.message.contains("sidecar")), "{issues:?}");
    // The file's own metadata is still there.
    assert_eq!(
        detail(&env, "three.jpg").await.description.as_deref(),
        Some("Café au lait")
    );
}
