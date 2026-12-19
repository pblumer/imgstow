//! Metadata export with the real catalog and file system provider (LIB-04.4,
//! LIB-04.2): the documented files, checksums read back from disk, XMP
//! sidecars (checked with exiftool when it is installed), the roundtrip of the
//! JSON records, refused targets, and removal of an export interrupted by a
//! crash. Originals are never changed.

use async_trait::async_trait;
use imgstow_application::export::{ExportAssetRecord, ExportManifest};
use imgstow_application::model::{
    AlbumKind, AssetChanges, AssetVersion, Export, ExportKind, ExportStatus, ExtractedMetadata, Job, PageStart,
    TimelineFilter, ToolStatus,
};
use imgstow_application::ports::{CatalogRepository, MetadataReader, StorageProvider, ThumbnailRenderer};
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{ExportId, Flag, JobId, JobStatus, MediaFormat, TagPath};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

struct NoMetadata;

#[async_trait]
impl MetadataReader for NoMetadata {
    async fn read(&self, _file: &Path, _format: MediaFormat) -> AppResult<ExtractedMetadata> {
        Ok(ExtractedMetadata::default())
    }
}

struct StubRenderer;

#[async_trait]
impl ThumbnailRenderer for StubRenderer {
    fn generator(&self) -> String {
        "stub 1".into()
    }
    async fn render(&self, _file: &Path, _format: MediaFormat, _edge: u32, output: &Path) -> AppResult<()> {
        tokio::fs::write(output, b"thumb").await.map_err(AppError::internal)
    }
    async fn tools(&self) -> Vec<ToolStatus> {
        Vec::new()
    }
}

fn app_on(catalog: Arc<SqliteCatalog>, data: &Path) -> App {
    App::new(
        catalog,
        Arc::new(FilesystemStorage::new()),
        Arc::new(NoMetadata),
        Arc::new(StubRenderer),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    )
}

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

async fn wait(app: &App, job: JobId) -> Job {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = app.get_job(job).await.unwrap();
        if current.status.is_terminal() {
            return current;
        }
        assert!(Instant::now() < deadline, "job did not finish: {current:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn write(base: &Path, rel: &str, content: &[u8]) {
    let path = base.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[tokio::test]
async fn metadata_export_writes_documented_files_and_never_touches_originals() {
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let media = dirs.path().join("Fotos");
    write(&media, "2024/a.jpg", b"photo a");
    write(&media, "2024/b.jpg", b"photo b");
    write(&media, "Ferien/=sum(1).jpg", b"photo c");
    write(&media, "Ferien/Tom & Jerry.jpg", b"photo d");
    let out = dirs.path().join("Exports");
    fs::create_dir_all(&out).unwrap();
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let app = app_on(catalog.clone(), data.path());
    let library = app.create_library("Familie: <2024>").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    wait(&app, job.id).await;
    let before = snapshot(&media);

    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 100)
        .await
        .unwrap();
    let id_of = |name: &str| page.items.iter().find(|a| a.file_name == name).unwrap().clone();
    let a = id_of("a.jpg");
    app.update_assets(
        library,
        vec![AssetVersion {
            id: a.id,
            revision: a.revision,
        }],
        AssetChanges {
            rating: Some(4),
            favorite: Some(true),
            flag: Some(Flag::Pick),
            add_tags: vec![
                TagPath::new("Reisen/Italien/Rom").unwrap(),
                TagPath::new("Tom & Jerry").unwrap(),
            ],
            ..AssetChanges::default()
        },
    )
    .await
    .unwrap();
    let folder = app
        .create_album(library, None, AlbumKind::Folder, "Ferien")
        .await
        .unwrap();
    let album = app
        .create_album(library, Some(folder.id), AlbumKind::Album, "Rom")
        .await
        .unwrap();
    app.change_album_items(album.id, vec![a.id], vec![]).await.unwrap();
    app.trash_assets(library, vec![id_of("b.jpg").id]).await.unwrap();

    // Never into a library folder, never a missing folder.
    for bad in [media.clone(), media.join("2024"), dirs.path().join("missing")] {
        assert!(
            app.start_export(library, bad.to_str().unwrap(), false, false)
                .await
                .is_err(),
            "{bad:?}"
        );
    }

    let export = app
        .start_export(library, out.to_str().unwrap(), false, false)
        .await
        .unwrap();
    assert_eq!(export.status, ExportStatus::Running);
    let job = wait(&app, export.job_id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!((job.discovered, job.processed, job.added), (3, 3, 3));
    let export = app.get_export(export.id).await.unwrap();
    assert_eq!(export.status, ExportStatus::Finished);
    assert!(
        export.folder.starts_with("imgstow-export-Familie_ _2024_-"),
        "{}",
        export.folder
    );
    let dir = out.join(&export.folder);
    let entries: Vec<String> = fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(entries, vec![export.folder.clone()], "no partial folder left");

    // The manifest lists every other file with size and checksum read from disk.
    let manifest: ExportManifest = serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        (manifest.format.as_str(), manifest.format_version),
        ("imgstow.export", 1)
    );
    assert_eq!(manifest.counts.assets, 3);
    assert_eq!((manifest.counts.sidecars, manifest.counts.albums), (3, 2));
    let on_disk = FilesystemStorage::new().export_checksums(&dir).await.unwrap();
    let listed: Vec<_> = on_disk.into_iter().filter(|f| f.path != "manifest.json").collect();
    assert_eq!(listed, manifest.files);
    assert_eq!(export.files, listed.len() as u64 + 1);
    for name in [
        "assets.jsonl",
        "assets.csv",
        "albums.json",
        "smart_albums.json",
        "README.txt",
    ] {
        assert!(manifest.files.iter().any(|f| f.path == name), "{name}");
    }

    // Records parse back into the documented types (roundtrip) and match the catalog.
    let records: Vec<ExportAssetRecord> = fs::read_to_string(dir.join("assets.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(records.len(), 3, "the trash is left out");
    let rec = records.iter().find(|r| r.id == a.id).unwrap();
    assert_eq!((rec.rating, rec.favorite, rec.flag), (4, true, Flag::Pick));
    assert_eq!(
        rec.tags,
        vec!["Reisen/Italien/Rom".to_owned(), "Tom & Jerry".to_owned()]
    );
    assert_eq!(rec.albums, vec![album.id]);
    let sidecar = rec.locations[0].sidecar.clone().unwrap();
    assert_eq!(sidecar, "xmp/Fotos/2024/a.jpg.xmp");
    let again: ExportAssetRecord = serde_json::from_str(&serde_json::to_string(rec).unwrap()).unwrap();
    assert_eq!(&again, rec);
    let xmp = fs::read_to_string(dir.join(&sidecar)).unwrap();
    assert!(xmp.contains("<rdf:li>Reisen|Italien|Rom</rdf:li>"));
    assert!(xmp.contains("<rdf:li>Ferien/Rom</rdf:li>"));

    // CSV: header plus one row per file; a name that looks like a formula is defused.
    let csv = fs::read_to_string(dir.join("assets.csv")).unwrap();
    assert_eq!(csv.lines().count(), 4);
    assert!(csv.contains(",'=sum(1).jpg") || csv.contains("Ferien/=sum(1).jpg"));

    // Other programs read the sidecars (exiftool, when installed).
    if let Ok(output) = std::process::Command::new("exiftool")
        .args([
            "-j",
            "-XMP:Rating",
            "-XMP:Subject",
            "-XMP:HierarchicalSubject",
            "-XMP:DateTimeOriginal",
        ])
        .arg(dir.join(&sidecar))
        .output()
    {
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let tags = &json[0];
        assert_eq!(tags["Rating"], 4, "{tags}");
        assert_eq!(tags["Subject"], serde_json::json!(["Rom", "Tom & Jerry"]), "{tags}");
        assert_eq!(
            tags["HierarchicalSubject"],
            serde_json::json!(["Reisen|Italien|Rom", "Tom & Jerry"]),
            "{tags}"
        );
    }

    assert_eq!(
        snapshot(&media),
        before,
        "originals untouched, no sidecars next to them"
    );

    // With the trash, the trashed medium is exported too; the name is not reused.
    let second = app
        .start_export(library, out.to_str().unwrap(), true, false)
        .await
        .unwrap();
    wait(&app, second.job_id).await;
    let second = app.get_export(second.id).await.unwrap();
    assert_eq!(second.assets, 4);
    assert_ne!(second.folder, export.folder);
    assert_eq!(app.list_exports(library).await.unwrap().len(), 2);
}

#[tokio::test]
async fn an_export_interrupted_by_a_crash_is_removed_at_start() {
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let out = dirs.path().join("Exports");
    fs::create_dir_all(&out).unwrap();
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let app = app_on(catalog.clone(), data.path());
    let library = app.create_library("L").await.unwrap().id;
    let id = ExportId::new();
    let partial = format!(".imgstow-export-{id}.partial");
    write(&out.join(&partial), "xmp/a.jpg.xmp", b"half");
    write(&out, "keep.txt", b"not ours");
    let job = Job {
        id: JobId::new(),
        kind: imgstow_application::model::JobKind::Export,
        library_id: library,
        storage_root_id: None,
        status: JobStatus::Running,
        discovered: 0,
        processed: 0,
        added: 0,
        updated: 0,
        unchanged: 0,
        missing: 0,
        error_count: 0,
        warning_count: 0,
        message: None,
        created_at: time::OffsetDateTime::now_utc(),
        finished_at: None,
    };
    catalog.create_job(&job).await.unwrap();
    catalog
        .insert_export(&Export {
            id,
            library_id: library,
            job_id: job.id,
            kind: ExportKind::Metadata,
            parent: path_string(&out),
            folder: partial.clone(),
            status: ExportStatus::Running,
            include_trashed: false,
            include_originals: false,
            assets: 0,
            files: 0,
            bytes: 0,
            message: None,
            created_at: time::OffsetDateTime::now_utc(),
            finished_at: None,
        })
        .await
        .unwrap();

    // Restart: the job is interrupted and the partial folder is gone.
    let restarted = app_on(catalog.clone(), data.path());
    restarted.recover().await.unwrap();
    assert!(!out.join(&partial).exists());
    assert!(out.join("keep.txt").exists(), "nothing else is removed");
    let export = restarted.get_export(id).await.unwrap();
    assert_eq!(export.status, ExportStatus::Failed);
    assert!(export.message.unwrap().contains("removed"));
    assert_eq!(restarted.get_job(job.id).await.unwrap().status, JobStatus::Interrupted);

    // Only folders named like an unfinished export are ever removed.
    let err = FilesystemStorage::new().remove_partial_export(&out).await.unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)));
    assert!(out.join("keep.txt").exists());
}

fn path_string(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

#[tokio::test]
async fn full_export_copies_and_verifies_originals() {
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let media = dirs.path().join("Fotos");
    write(&media, "a.jpg", b"photo a");
    write(&media, "2024/b.jpg", b"photo b");
    write(&media, "c.jpg", b"photo c");
    let out = dirs.path().join("Exports");
    fs::create_dir_all(&out).unwrap();
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let app = app_on(catalog, data.path());
    let library = app.create_library("Familie").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    wait(&app, job.id).await;
    // After the scan: b changes, c disappears.
    fs::write(media.join("2024/b.jpg"), b"photo b, edited").unwrap();
    fs::remove_file(media.join("c.jpg")).unwrap();
    let before = snapshot(&media);

    let export = app
        .start_export(library, out.to_str().unwrap(), false, true)
        .await
        .unwrap();
    assert!(export.include_originals);
    let job = wait(&app, export.job_id).await;
    assert_eq!(job.status, JobStatus::CompletedWithErrors, "{job:?}");
    let issues = app.job_issues(job.id, 100).await.unwrap();
    assert_eq!(issues.len(), 2, "{issues:?}");
    let export = app.get_export(export.id).await.unwrap();
    assert_eq!(export.status, ExportStatus::Finished);
    let dir = out.join(&export.folder);

    let manifest: ExportManifest = serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest.kind, "full");
    assert_eq!((manifest.counts.originals, manifest.counts.originals_skipped), (2, 1));
    let folder = &manifest.roots[0].sidecar_folder;
    let copy = dir.join("originals").join(folder);
    assert_eq!(fs::read(copy.join("a.jpg")).unwrap(), b"photo a");
    assert_eq!(fs::read(copy.join("2024/b.jpg")).unwrap(), b"photo b, edited");
    assert!(!copy.join("c.jpg").exists());
    assert_eq!(
        fs::metadata(copy.join("a.jpg")).unwrap().modified().unwrap(),
        fs::metadata(media.join("a.jpg")).unwrap().modified().unwrap(),
        "the copy keeps the modification time"
    );
    let on_disk = FilesystemStorage::new().export_checksums(&dir).await.unwrap();
    let listed: Vec<_> = on_disk.into_iter().filter(|f| f.path != "manifest.json").collect();
    assert_eq!(listed, manifest.files, "originals are listed with their checksums");
    assert!(
        listed
            .iter()
            .any(|f| f.path == format!("originals/{folder}/2024/b.jpg"))
    );
    let records: Vec<ExportAssetRecord> = fs::read_to_string(dir.join("assets.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let originals: Vec<Option<String>> = records
        .iter()
        .flat_map(|r| r.locations.iter().map(|l| l.original.clone()))
        .collect();
    assert_eq!(originals.iter().filter(|o| o.is_some()).count(), 2);
    assert!(
        fs::read_to_string(dir.join("README.txt"))
            .unwrap()
            .starts_with("imgstow full export")
    );
    assert_eq!(snapshot(&media), before, "originals are never changed");

    // A full export applies like a metadata export.
    let preview = app
        .preview_apply_export(library, dir.to_str().unwrap(), Default::default())
        .await
        .unwrap();
    assert_eq!(
        (preview.records, preview.matched),
        (3, 3),
        "matched by the catalog checksums"
    );
}
