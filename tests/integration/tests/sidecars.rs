//! LIB-04.2/04.3 (ADR 0038): marks are written into XMP sidecars next to files
//! in managed folders, merged with what other programs wrote, atomically and
//! never into referenced folders. Originals stay byte-identical.

use imgstow_application::model::{AssetChanges, AssetVersion, Job, PageStart, SidecarState, TimelineFilter};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{AssetId, Flag, JobId, JobStatus, LibraryId, StorageRootId, TagPath};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FOREIGN: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="darktable">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:darktable="http://darktable.sf.net/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    darktable:xmp_version="5"
    xmp:Rating="2">
   <darktable:history><rdf:Seq><rdf:li darktable:operation="exposure"/></rdf:Seq></darktable:history>
   <dc:subject><rdf:Bag><rdf:li>trip</rdf:li></rdf:Bag></dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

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

/// Every file below `dir` (the work area of a managed folder left out).
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            if e.file_name().to_string_lossy().starts_with(".imgstow") {
                continue;
            }
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
            } else {
                out.insert(e.path(), fs::read(e.path()).unwrap());
            }
        }
    }
    out
}

struct Env {
    app: App,
    library: LibraryId,
    managed: PathBuf,
    managed_root: StorageRootId,
    referenced: tempfile::TempDir,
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

    async fn change(&self, name: &str, changes: AssetChanges) {
        let id = self.id(name).await;
        let revision = self.app.get_asset(id).await.unwrap().summary.revision;
        let result = self
            .app
            .update_assets(self.library, vec![AssetVersion { id, revision }], changes)
            .await
            .unwrap();
        assert_eq!(result.updated.len(), 1);
    }

    async fn state(&self, name: &str) -> (SidecarState, Option<String>) {
        let detail = self.app.get_asset(self.id(name).await).await.unwrap();
        let l = &detail.locations[0];
        (l.sidecar_state, l.sidecar_error.clone())
    }
}

async fn env() -> Env {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let data = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let referenced = tempfile::tempdir().unwrap();
    let app = App::new(
        Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap()),
        Arc::new(FilesystemStorage::new()),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 1,
            scan_concurrency: 2,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let library = app.create_library("Family").await.unwrap().id;
    let managed = base.path().join("Photos");
    let root = app
        .add_managed_folder(library, managed.to_str().unwrap())
        .await
        .unwrap();
    let managed = PathBuf::from(&root.location);
    // Files that got into the managed folder (as an import would put them).
    fs::create_dir(managed.join("2024")).unwrap();
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        fs::copy(
            fixtures.join("exif-digitized-only.jpg"),
            managed.join("2024").join(name),
        )
        .unwrap();
    }
    // c.jpg already has a Lightroom-style sidecar written by another program.
    fs::write(managed.join("2024/c.xmp"), FOREIGN).unwrap();
    fs::copy(
        fixtures.join("exif-digitized-only.jpg"),
        referenced.path().join("d.jpg"),
    )
    .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    assert_eq!(wait(&app, job.id).await.status, JobStatus::Succeeded);
    let other = app
        .add_referenced_folder(library, referenced.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(other.id).await.unwrap();
    assert_eq!(wait(&app, job.id).await.status, JobStatus::Succeeded);
    Env {
        app,
        library,
        managed,
        managed_root: root.id,
        referenced,
        _dirs: (data, base),
    }
}

#[tokio::test]
async fn marks_are_merged_into_sidecars_next_to_managed_files_only() {
    let e = env().await;
    let originals: Vec<Vec<u8>> = ["a.jpg", "b.jpg", "c.jpg"]
        .iter()
        .map(|n| fs::read(e.managed.join("2024").join(n)).unwrap())
        .collect();
    let referenced_before = snapshot(e.referenced.path());
    e.app.sync_sidecars(None).await.unwrap();

    // c.jpg took its rating 2 from the sidecar; the sidecar keeps everything
    // the other program wrote and gets imgstow's properties.
    let c = fs::read_to_string(e.managed.join("2024/c.xmp")).unwrap();
    assert!(c.contains("darktable:operation=\"exposure\""), "{c}");
    assert!(c.contains("<rdf:li>trip</rdf:li>"), "{c}");
    assert!(c.contains("imgstow:Rating=\"2\""), "{c}");
    assert_eq!(e.state("c.jpg").await, (SidecarState::Current, None));
    // Unmarked files get no sidecar.
    assert!(!e.managed.join("2024/a.jpg.xmp").exists());
    assert_eq!(e.state("a.jpg").await, (SidecarState::Current, None));

    // Marks are written next to the managed file, never into the referenced folder.
    e.change(
        "a.jpg",
        AssetChanges {
            rating: Some(4),
            flag: Some(Flag::Pick),
            add_tags: vec![TagPath::new("Family/Anna").unwrap()],
            ..AssetChanges::default()
        },
    )
    .await;
    e.change(
        "d.jpg",
        AssetChanges {
            rating: Some(5),
            ..AssetChanges::default()
        },
    )
    .await;
    // The change starts a sync in the background; this one waits for it.
    let report = e.app.sync_sidecars(None).await.unwrap();
    assert_eq!(report.failed, 0);
    let a = fs::read_to_string(e.managed.join("2024/a.jpg.xmp")).unwrap();
    for expected in [
        "xmp:Rating=\"4\"",
        "imgstow:Flag=\"pick\"",
        "<rdf:li>Anna</rdf:li>",
        "<rdf:li>Family|Anna</rdf:li>",
    ] {
        assert!(a.contains(expected), "{expected} missing in {a}");
    }
    assert_eq!(e.state("a.jpg").await, (SidecarState::Current, None));
    assert_eq!(e.state("d.jpg").await.0, SidecarState::CatalogOnly);
    assert_eq!(snapshot(e.referenced.path()), referenced_before);

    // The next scan reads the sidecar imgstow wrote and nothing is due.
    let job = e.app.start_scan(e.managed_root).await.unwrap();
    assert_eq!(wait(&e.app, job.id).await.status, JobStatus::Succeeded);
    let report = e.app.sync_sidecars(None).await.unwrap();
    assert_eq!(report.written, 0, "{report:?}");
    let detail = e.app.get_asset(e.id("a.jpg").await).await.unwrap();
    assert_eq!(detail.locations[0].sidecar_path.as_deref(), Some("2024/a.jpg.xmp"));
    assert!(
        detail.keywords.iter().any(|k| k == "Family/Anna"),
        "{:?}",
        detail.keywords
    );

    // A sidecar that is not XMP is left as it is, with the reason shown.
    fs::write(e.managed.join("2024/c.xmp"), "not an xmp packet <").unwrap();
    e.change(
        "c.jpg",
        AssetChanges {
            favorite: Some(true),
            ..AssetChanges::default()
        },
    )
    .await;
    e.app.sync_sidecars(None).await.unwrap();
    assert_eq!(
        fs::read_to_string(e.managed.join("2024/c.xmp")).unwrap(),
        "not an xmp packet <"
    );
    let (state, error) = e.state("c.jpg").await;
    assert_eq!(state, SidecarState::Failed);
    assert!(error.unwrap().contains("left as it is"));

    // Originals are never touched, no temporary file is left behind.
    for (n, before) in ["a.jpg", "b.jpg", "c.jpg"].iter().zip(&originals) {
        assert_eq!(&fs::read(e.managed.join("2024").join(n)).unwrap(), before, "{n}");
    }
    let staging = e.managed.join(".imgstow/staging");
    let left = fs::read_dir(&staging).map(|d| d.count()).unwrap_or(0);
    assert_eq!(left, 0, "temporary files left in {}", staging.display());
}

#[tokio::test]
async fn changes_are_written_in_the_background() {
    let e = env().await;
    e.change(
        "b.jpg",
        AssetChanges {
            rating: Some(3),
            ..AssetChanges::default()
        },
    )
    .await;
    let target = e.managed.join("2024/b.jpg.xmp");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !target.exists() {
        assert!(Instant::now() < deadline, "the sidecar was not written");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(fs::read_to_string(&target).unwrap().contains("xmp:Rating=\"3\""));
}
