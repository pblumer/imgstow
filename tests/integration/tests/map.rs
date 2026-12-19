//! LIB-02.6 (ADR 0040): media with a GPS position are grouped for the map,
//! and a place on the map filters the timeline. Uses the EXIF fixtures (Zurich
//! and a position in the southern and western hemispheres); exiftool-dependent
//! parts skip with a notice unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::model::{GeoArea, Job, MapTiles, PageStart, TimelineFilter};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{JobId, JobStatus, LibraryId};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn exiftool_present() -> bool {
    let ok = Command::new("exiftool")
        .arg("-ver")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "exiftool is required but missing"
        );
        eprintln!("skipping: exiftool is not installed");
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

async fn names(app: &App, library: LibraryId, area: &str) -> Vec<String> {
    let filter = TimelineFilter {
        area: Some(GeoArea::parse(area).unwrap()),
        ..TimelineFilter::default()
    };
    let page = app
        .list_assets(library, filter, PageStart::Beginning, 50)
        .await
        .unwrap();
    let mut names: Vec<String> = page.items.into_iter().map(|a| a.file_name).collect();
    names.sort();
    names
}

#[tokio::test]
async fn media_are_grouped_on_the_map_and_places_filter_the_timeline() {
    if !exiftool_present() {
        return;
    }
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let data = tempfile::tempdir().unwrap();
    let photos = tempfile::tempdir().unwrap();
    // Two photos in Zurich, one far south-west, one without a position.
    fs::copy(fixtures.join("exif-full-rot6.jpg"), photos.path().join("zurich.jpg")).unwrap();
    fs::copy(fixtures.join("format-rot6.webp"), photos.path().join("zurich.webp")).unwrap();
    fs::copy(fixtures.join("exif-south-west.jpg"), photos.path().join("far.jpg")).unwrap();
    fs::copy(
        fixtures.join("exif-digitized-only.jpg"),
        photos.path().join("nowhere.jpg"),
    )
    .unwrap();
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
    let root = app
        .add_referenced_folder(library, photos.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    assert_eq!(wait(&app, job.id).await.status, JobStatus::Succeeded);

    // The whole world at zoom 2: Zurich is one marker of two, the other one.
    let world = GeoArea::parse("-90,-180,90,180").unwrap();
    let view = app.map(library, TimelineFilter::default(), world, 2).await.unwrap();
    assert_eq!((view.located, view.unlocated), (3, 1));
    let mut counts: Vec<u64> = view.clusters.iter().map(|c| c.count).collect();
    counts.sort();
    assert_eq!(counts, vec![1, 2]);
    let zurich = view.clusters.iter().find(|c| c.count == 2).unwrap();
    assert!((zurich.latitude - 47.3769).abs() < 0.01 && (zurich.longitude - 8.5417).abs() < 0.01);
    // A marker's cell filters the timeline to exactly its media.
    assert_eq!(
        names(&app, library, &zurich.area).await,
        vec!["zurich.jpg", "zurich.webp"]
    );
    let far = view.clusters.iter().find(|c| c.count == 1).unwrap();
    assert_eq!(names(&app, library, &far.area).await, vec!["far.jpg"]);

    // Only the visible part is grouped; the counts stay for the whole filter.
    let europe = GeoArea::parse("35,-10,60,30").unwrap();
    let view = app.map(library, TimelineFilter::default(), europe, 5).await.unwrap();
    assert_eq!(view.clusters.len(), 1);
    assert_eq!(view.located, 3);
    // Across the 180° meridian (west greater than east).
    assert_eq!(names(&app, library, "-40,170,-30,-140").await, vec!["far.jpg"]);
    assert!(names(&app, library, "-40,170,-30,-160").await.is_empty());
    // The trash and other filters apply as in the timeline.
    let far_id = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap()
        .items
        .into_iter()
        .find(|a| a.file_name == "far.jpg")
        .unwrap()
        .id;
    app.trash_assets(library, vec![far_id]).await.unwrap();
    let view = app.map(library, TimelineFilter::default(), world, 2).await.unwrap();
    assert_eq!((view.located, view.clusters.len()), (2, 1));
    assert!(app.map(library, TimelineFilter::default(), world, 20).await.is_err());

    // The tile choice is stored and opens the page policy for that host.
    assert_eq!(app.map_settings().await.unwrap().tiles, MapTiles::Offline);
    app.set_map_tiles(MapTiles::OpenStreetMap).await.unwrap();
    assert_eq!(app.tile_origin().as_deref(), Some("https://tile.openstreetmap.org"));
    let settings = app.map_settings().await.unwrap();
    assert_eq!(settings.attribution.as_deref(), Some("© OpenStreetMap contributors"));
}
