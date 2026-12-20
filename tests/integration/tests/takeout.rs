//! Google Takeout import (IMP-03, ADR 0051): archives in two parts are
//! extracted safely, the JSON sidecars are matched (variants, missing),
//! capture time, position and description fill what the file does not say,
//! favourites and album folders are taken over, media in the trash are left
//! out, and the extraction folder goes when the import is over.

use imgstow_application::model::{AlbumKind, ImportLayout, ImportSourceKind, ImportStatus};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{CaptureTimeSource, JobId, JobStatus};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tools_present() -> bool {
    let ok = ["vipsthumbnail", "vipsheader"].iter().all(|t| {
        std::process::Command::new(t)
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

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/media")
            .join(name),
    )
    .unwrap()
}

fn write_zip(path: &Path, entries: &[(&str, Vec<u8>)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn sidecar(title: &str, extra: &str) -> Vec<u8> {
    format!(r#"{{"title":"{title}","photoTakenTime":{{"timestamp":"1559585700"}}{extra}}}"#).into_bytes()
}

async fn wait(app: &App, job: JobId) -> JobStatus {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let status = app.get_job(job).await.unwrap().status;
        if status.is_terminal() {
            return status;
        }
        assert!(Instant::now() < deadline, "job {job} did not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn takeout_archives_are_imported_with_their_sidecars() {
    if !tools_present() {
        return;
    }
    let data = tempfile::tempdir().unwrap();
    let downloads = data.path().join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let photos = "Takeout/Google Photos";
    let lake = sidecar(
        "no-exif.png",
        r#","description":"Lake","favorited":true,"geoData":{"latitude":47.37,"longitude":8.54}"#,
    );
    write_zip(
        &downloads.join("takeout-20240101T000000Z-001.zip"),
        &[
            (
                &format!("{photos}/Photos from 2019/no-exif.png"),
                fixture("no-exif.png"),
            ),
            (
                &format!("{photos}/Photos from 2019/no-exif.png.supplemental-metadata.json"),
                lake.clone(),
            ),
            (
                &format!("{photos}/Photos from 2019/exif-full-rot6.jpg"),
                fixture("exif-full-rot6.jpg"),
            ),
            (
                &format!("{photos}/Photos from 2019/exif-full-rot6.jpg.json"),
                sidecar("exif-full-rot6.jpg", ""),
            ),
            (
                &format!("{photos}/Photos from 2019/similar-other.jpg"),
                fixture("similar-other.jpg"),
            ),
            ("Takeout/Google Photos/../../evil.jpg", b"evil".to_vec()),
            ("Takeout/Mail/all.mbox", b"mail".to_vec()),
        ],
    );
    write_zip(
        &downloads.join("takeout-20240101T000000Z-002.zip"),
        &[
            (&format!("{photos}/Trip to Rome/no-exif.png"), fixture("no-exif.png")),
            (&format!("{photos}/Trip to Rome/no-exif.png.json"), lake),
            (
                &format!("{photos}/Trip to Rome/metadata.json"),
                br#"{"title":"Trip to Rome","description":""}"#.to_vec(),
            ),
            (&format!("{photos}/Trash/similar-base.jpg"), fixture("similar-base.jpg")),
            (
                &format!("{photos}/Trash/similar-base.jpg.json"),
                sidecar("similar-base.jpg", r#","trashed":true"#),
            ),
        ],
    );
    let managed = data.path().join("library");
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let app = App::new(
        catalog,
        Arc::new(FilesystemStorage::new()),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let library = app.create_library("Family").await.unwrap().id;
    let target = app
        .add_managed_folder(library, managed.to_str().unwrap())
        .await
        .unwrap()
        .id;
    // An album of that name exists already: it is reused.
    let rome = app
        .create_album(library, None, AlbumKind::Album, "Trip to Rome")
        .await
        .unwrap()
        .id;

    let import = app
        .create_import(library, downloads.to_str().unwrap(), target, ImportLayout::YearMonth)
        .await
        .unwrap();
    assert_eq!(import.source_kind, ImportSourceKind::Takeout);
    let status = wait(&app, import.plan_job_id.unwrap()).await;
    let issues = app.job_issues(import.plan_job_id.unwrap(), 50).await.unwrap();
    assert_eq!(status, JobStatus::Succeeded, "{issues:?}");
    assert!(
        issues.iter().any(|i| i.item.contains("evil")),
        "the unsafe entry is reported: {issues:?}"
    );
    assert!(!data.path().join("evil.jpg").exists());
    let planned = app.get_import(import.id).await.unwrap();
    assert_eq!(planned.status, ImportStatus::Planned);
    assert_eq!((planned.summary.to_copy, planned.summary.duplicates), (3, 1));
    let takeout = planned.takeout.clone().unwrap();
    assert_eq!(
        (
            takeout.archives,
            takeout.with_sidecar,
            takeout.without_sidecar,
            takeout.ambiguous,
            takeout.albums,
            takeout.trashed,
            takeout.favorites,
        ),
        (2, 3, 1, 0, 1, 1, 1),
        "{takeout:?}"
    );
    let extracted = data.path().join("imports").join(import.id.to_string());
    assert!(extracted.is_dir());

    let started = app.start_import(import.id).await.unwrap();
    let status = wait(&app, started.copy_job_id.unwrap()).await;
    let issues = app.job_issues(started.copy_job_id.unwrap(), 50).await.unwrap();
    assert_eq!(status, JobStatus::Succeeded, "{issues:?}");
    assert_eq!(app.get_import(import.id).await.unwrap().status, ImportStatus::Finished);
    assert!(!extracted.exists(), "the extraction folder is removed");

    let page = app
        .list_assets(
            library,
            Default::default(),
            imgstow_application::model::PageStart::Beginning,
            50,
        )
        .await
        .unwrap();
    let mut names: Vec<_> = page.items.iter().map(|a| a.file_name.clone()).collect();
    names.sort();
    assert_eq!(names, ["exif-full-rot6.jpg", "no-exif.png", "similar-other.jpg"]);
    let by_name = |name: &str| page.items.iter().find(|a| a.file_name == name).unwrap().id;

    // The sidecar fills what the file does not say.
    let png = app.get_asset(by_name("no-exif.png")).await.unwrap();
    assert_eq!(png.summary.capture_source, CaptureTimeSource::Takeout);
    assert_eq!((png.gps_latitude, png.gps_longitude), (Some(47.37), Some(8.54)));
    assert_eq!(png.description.as_deref(), Some("Lake"));
    assert!(png.summary.favorite);
    // The file's own time wins.
    let jpg = app.get_asset(by_name("exif-full-rot6.jpg")).await.unwrap();
    assert_eq!(jpg.summary.capture_source, CaptureTimeSource::ExifOriginal);
    assert!(!jpg.summary.favorite);

    // The album folder went into the existing album.
    let albums = app.list_albums(library).await.unwrap();
    assert_eq!(albums.iter().filter(|a| a.name == "Trip to Rome").count(), 1);
    assert_eq!(albums.iter().find(|a| a.id == rome).unwrap().count, 1);
}

/// Extracted archives do not outlive their import: a discarded import removes
/// them, a plan interrupted by a crash is dropped with them at the next start,
/// and folders of unknown imports are swept then (M4 robustness).
#[tokio::test]
async fn extraction_folders_do_not_outlive_their_imports() {
    use imgstow_application::ports::CatalogRepository;
    if !tools_present() {
        return;
    }
    let data = tempfile::tempdir().unwrap();
    let downloads = data.path().join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    write_zip(
        &downloads.join("takeout-001.zip"),
        &[
            ("Takeout/Google Photos/2019/no-exif.png", fixture("no-exif.png")),
            (
                "Takeout/Google Photos/2019/no-exif.png.json",
                sidecar("no-exif.png", ""),
            ),
        ],
    );
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let make = |catalog: Arc<SqliteCatalog>| {
        let data = data.path().to_path_buf();
        async move {
            App::new(
                catalog,
                Arc::new(FilesystemStorage::new()),
                Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
                Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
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
    };
    let app = make(catalog.clone()).await;
    let library = app.create_library("Family").await.unwrap().id;
    let target = app
        .add_managed_folder(library, data.path().join("library").to_str().unwrap())
        .await
        .unwrap()
        .id;
    let imports = data.path().join("imports");
    let plan = |app: App| {
        let downloads = downloads.clone();
        async move {
            let import = app
                .create_import(library, downloads.to_str().unwrap(), target, ImportLayout::Flat)
                .await
                .unwrap();
            assert_eq!(wait(&app, import.plan_job_id.unwrap()).await, JobStatus::Succeeded);
            import.id
        }
    };

    // Discarded: removed at once.
    let discarded = plan(app.clone()).await;
    assert!(imports.join(discarded.to_string()).is_dir());
    app.discard_import(discarded).await.unwrap();
    assert!(!imports.join(discarded.to_string()).exists());

    // A crash while planning (the status says so): dropped at the next start.
    let crashed = plan(app.clone()).await;
    catalog
        .set_import_status(crashed, ImportStatus::Planning, None, None, None)
        .await
        .unwrap();
    // Leftovers of imports the catalog does not know.
    std::fs::create_dir_all(imports.join("not-an-import/Takeout")).unwrap();
    std::fs::create_dir_all(imports.join(imgstow_domain::ImportId::new().to_string())).unwrap();
    // A planned import keeps its extraction for the copy.
    let kept = plan(app.clone()).await;
    drop(app);

    let restarted = make(catalog.clone()).await;
    restarted.recover().await.unwrap();
    assert_eq!(
        restarted.get_import(crashed).await.unwrap().status,
        ImportStatus::Failed
    );
    let left: Vec<String> = std::fs::read_dir(&imports)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, [kept.to_string()]);
    // And the kept import still copies from it.
    let started = restarted.start_import(kept).await.unwrap();
    assert_eq!(
        wait(&restarted, started.copy_job_id.unwrap()).await,
        JobStatus::Succeeded
    );
    assert!(!imports.join(kept.to_string()).exists());
}
