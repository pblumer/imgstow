//! LIB-03.5 (ADR 0039): similar photos are found by a perceptual hash of
//! their thumbnails, grouped by level and only ever changed by a decision
//! (trash, or "checked"). Tool-dependent; skips with a notice unless
//! IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{Job, PageStart, SimilarLevel, TimelineFilter};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{AssetId, JobId, JobStatus, LibraryId};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tools_present() -> bool {
    let ok = ["vipsthumbnail", "vipsheader"].iter().all(|t| {
        Command::new(t)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !ok {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "media tools are required but missing"
        );
        eprintln!("skipping: libvips tools are not installed");
    }
    ok
}

async fn wait(app: &App, job: JobId) -> Job {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let j = app.get_job(job).await.unwrap();
        if j.status.is_terminal() {
            return j;
        }
        assert!(Instant::now() < deadline, "job did not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

struct Env {
    app: App,
    library: LibraryId,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

impl Env {
    async fn id(&self, name: &str) -> AssetId {
        let page = self
            .app
            .list_assets(self.library, TimelineFilter::default(), PageStart::Beginning, 50)
            .await
            .unwrap();
        page.items.iter().find(|a| a.file_name == name).unwrap().id
    }

    /// File names per open group.
    async fn groups(&self, level: SimilarLevel, ignored: bool) -> Vec<BTreeSet<String>> {
        let page = self
            .app
            .similar_groups(self.library, level, None, None, ignored)
            .await
            .unwrap();
        page.groups
            .iter()
            .map(|g| g.assets.iter().map(|a| a.locations[0].relative_path.clone()).collect())
            .collect()
    }
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

async fn env() -> Env {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let data = tempfile::tempdir().unwrap();
    let photos = tempfile::tempdir().unwrap();
    for name in ["base", "small", "bright", "crop", "burst", "other"] {
        fs::copy(
            fixtures.join(format!("similar-{name}.jpg")),
            photos.path().join(format!("{name}.jpg")),
        )
        .unwrap();
    }
    // An identical copy (a bit-identical duplicate, ADR 0017) and a video.
    fs::copy(fixtures.join("similar-base.jpg"), photos.path().join("copy.jpg")).unwrap();
    fs::copy(fixtures.join("video-rot90.mp4"), photos.path().join("clip.mp4")).unwrap();
    let app = App::new(
        Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap()),
        Arc::new(FilesystemStorage::new()),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 2,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let library = app.create_library("Family").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, photos.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    assert_eq!(wait(&app, job.id).await.status, JobStatus::Succeeded);
    Env {
        app,
        library,
        _dirs: (data, photos),
    }
}

#[tokio::test]
async fn similar_photos_are_grouped_and_changed_only_by_decision() {
    if !tools_present() {
        return;
    }
    let e = env().await;
    // The scan asked for hashing in the background; this waits for it and
    // does the rest. Six photo contents (the copy shares one), no video.
    e.app.hash_similar_photos().await.unwrap();
    let summary = e.app.similar_summary(e.library, SimilarLevel::Close).await.unwrap();
    assert_eq!(
        (
            summary.progress.hashed,
            summary.progress.pending,
            summary.progress.failed
        ),
        (6, 0, 0)
    );
    assert_eq!(
        e.app.hash_similar_photos().await.unwrap().hashed,
        0,
        "nothing is hashed twice"
    );

    // Close: the picture, its identical copy and its resized, brightened and
    // cropped variants. The unrelated picture is in no group.
    let close = e.groups(SimilarLevel::Close, false).await;
    assert_eq!(close.len(), 1, "{close:?}");
    assert!(close[0].is_superset(&names(&["base.jpg", "copy.jpg", "small.jpg", "bright.jpg", "crop.jpg"])));
    assert!(!close[0].contains("other.jpg"));
    assert_eq!((summary.groups, summary.media), (1, close[0].len() as u64));
    // Loose: the next picture of the series joins.
    let loose = e.groups(SimilarLevel::Loose, false).await;
    assert_eq!(loose.len(), 1, "{loose:?}");
    assert!(loose[0].contains("burst.jpg") && !loose[0].contains("other.jpg"));

    // Marked as checked: it no longer counts and is listed separately.
    let page = e
        .app
        .similar_groups(e.library, SimilarLevel::Close, None, None, false)
        .await
        .unwrap();
    let group = &page.groups[0];
    assert!(page.next_cursor.is_none());
    e.app
        .set_similar_ignored(e.library, group.contents.clone(), true)
        .await
        .unwrap();
    let summary = e.app.similar_summary(e.library, SimilarLevel::Close).await.unwrap();
    assert_eq!((summary.groups, summary.ignored), (0, 1));
    assert_eq!(e.groups(SimilarLevel::Close, true).await, close);
    // Loose has the series picture, which was not checked: the group is open.
    assert_eq!(e.groups(SimilarLevel::Loose, false).await.len(), 1);
    e.app
        .set_similar_ignored(e.library, group.contents.clone(), false)
        .await
        .unwrap();

    // Deciding means moving to the trash. With only copies of one content
    // left, it is no similar group any more (but an identical duplicate).
    let mut trash = Vec::new();
    for name in ["small.jpg", "bright.jpg", "crop.jpg", "burst.jpg"] {
        trash.push(e.id(name).await);
    }
    e.app.trash_assets(e.library, trash).await.unwrap();
    assert!(e.groups(SimilarLevel::Loose, false).await.is_empty());
    assert_eq!(e.app.duplicate_summary(e.library).await.unwrap().groups, 1);

    // Bad input is refused.
    for contents in [vec![], vec!["nope".to_owned()]] {
        assert!(e.app.set_similar_ignored(e.library, contents, true).await.is_err());
    }
    assert!(
        e.app
            .similar_groups(e.library, SimilarLevel::Close, Some("garbage"), None, false)
            .await
            .is_err()
    );
}
