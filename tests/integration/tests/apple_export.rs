//! Import of a folder exported from Apple Photos (IMP-02, ADR 0052): the XMP
//! sidecars ("Export IPTC as XMP") come along next to the imported files and
//! their time, place and descriptions are read (a `<stem>.xmp` belongs to
//! every file of that stem, as in a scan); the photo and video of a
//! Live Photo stay together under one name so that they pair, even when their
//! own times would file them apart; edit files (`.AAE`) are left out.

use imgstow_application::model::{ImportLayout, MotionKind, PageStart, TimelineFilter};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{CaptureTimeSource, JobId, JobStatus};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::path::PathBuf;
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

/// An XMP sidecar as Apple Photos writes it.
fn apple_xmp(date: &str, extra: &str) -> String {
    format!(
        r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="XMP Core 6.0.0">
   <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
      <rdf:Description rdf:about=""
            xmlns:exif="http://ns.adobe.com/exif/1.0/"
            xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"
            xmlns:dc="http://purl.org/dc/elements/1.1/">
         <photoshop:DateCreated>{date}</photoshop:DateCreated>
         {extra}
      </rdf:Description>
   </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#
    )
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
async fn apple_exports_keep_their_sidecars_and_live_photos() {
    if !tools_present() {
        return;
    }
    let data = tempfile::tempdir().unwrap();
    let export = data.path().join("Export/Zürich, 3. Juni 2019");
    std::fs::create_dir_all(&export).unwrap();
    // A photo whose time and place were changed in Photos: only in the XMP.
    std::fs::write(export.join("IMG_0001.png"), fixture("no-exif.png")).unwrap();
    std::fs::write(
        export.join("IMG_0001.xmp"),
        apple_xmp(
            "2019-06-03T18:15:00+02:00",
            r#"<exif:GPSLatitude>47,22.2N</exif:GPSLatitude>
               <exif:GPSLongitude>8,32.4E</exif:GPSLongitude>
               <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Lake</rdf:li></rdf:Alt></dc:title>
               <dc:subject><rdf:Bag><rdf:li>Zürich</rdf:li></rdf:Bag></dc:subject>"#,
        ),
    )
    .unwrap();
    // A Live Photo; its photo was moved to another day in Photos.
    std::fs::write(export.join("IMG_0002.JPG"), fixture("live-photo.jpg")).unwrap();
    std::fs::write(export.join("IMG_0002.MOV"), fixture("live-photo.mov")).unwrap();
    std::fs::write(export.join("IMG_0002.xmp"), apple_xmp("2018-01-02T10:00:00+01:00", "")).unwrap();
    std::fs::write(export.join("IMG_0002.AAE"), b"<plist/>").unwrap();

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
    let managed = data.path().join("Library");
    let target = app
        .add_managed_folder(library, managed.to_str().unwrap())
        .await
        .unwrap()
        .id;
    let import = app
        .create_import(
            library,
            data.path().join("Export").to_str().unwrap(),
            target,
            ImportLayout::YearMonth,
        )
        .await
        .unwrap();
    let plan = import.plan_job_id.unwrap();
    assert_eq!(wait(&app, plan).await, JobStatus::Succeeded);
    let planned = app.get_import(import.id).await.unwrap();
    assert_eq!((planned.summary.to_copy, planned.summary.sidecars), (3, 3));
    let started = app.start_import(import.id).await.unwrap();
    let copy = started.copy_job_id.unwrap();
    let status = wait(&app, copy).await;
    let issues = app.job_issues(copy, 50).await.unwrap();
    assert_eq!(status, JobStatus::Succeeded, "{issues:?}");

    // Files and sidecars where they belong; the Live Photo stays together.
    let mut files: Vec<String> = walk(&managed);
    files.sort();
    assert_eq!(
        files,
        [
            "2018/01/IMG_0002.JPG",
            "2018/01/IMG_0002.JPG.xmp",
            "2018/01/IMG_0002.MOV",
            "2018/01/IMG_0002.MOV.xmp",
            "2019/06/IMG_0001.png",
            "2019/06/IMG_0001.png.xmp",
        ]
    );

    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    // The video of the Live Photo is part of its photo.
    assert_eq!(
        page.items.len(),
        2,
        "{:?}",
        page.items.iter().map(|a| &a.file_name).collect::<Vec<_>>()
    );
    let find = |name: &str| page.items.iter().find(|a| a.file_name == name).unwrap();
    assert_eq!(find("IMG_0002.JPG").motion, Some(MotionKind::Live));
    let photo = app.get_asset(find("IMG_0001.png").id).await.unwrap();
    assert_eq!(photo.summary.capture_source, CaptureTimeSource::XmpSidecar);
    assert_eq!(photo.summary.capture_local, "2019-06-03T18:15:00");
    assert_eq!(photo.summary.capture_offset.as_deref(), Some("+02:00"));
    let (lat, lon) = (photo.gps_latitude.unwrap(), photo.gps_longitude.unwrap());
    assert!((lat - 47.37).abs() < 1e-6 && (lon - 8.54).abs() < 1e-6, "{lat} {lon}");
    assert_eq!(photo.title.as_deref(), Some("Lake"));
    assert!(
        photo.locations[0]
            .sidecar_path
            .as_deref()
            .is_some_and(|p| p.ends_with("IMG_0001.png.xmp"))
    );
}

fn walk(root: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
}
