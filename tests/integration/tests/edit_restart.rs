//! M2 gate "recipe restart" (CAT-06, EDIT-01, ADR 0034): edits, their history
//! and the picture they render survive a restart of the server. A first
//! process edits and closes its catalog; a second one opens the same data
//! with an empty cache, renders the same pixels and continues undo and redo
//! where the first stopped. Originals stay byte-identical throughout. Skips
//! with a notice when libvips is missing, unless IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::edit::EditStep;
use imgstow_application::model::{PageStart, TimelineFilter};
use imgstow_application::ports::CatalogRepository;
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_domain::{EditRecipe, JobStatus};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tools_present() -> bool {
    let ok = ["vipsthumbnail", "vipsheader", "vips"].iter().all(|t| {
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

/// One server process: its own catalog connection and its own cache folder.
async fn start(data: &Path, cache: &str) -> (App, Arc<dyn CatalogRepository>) {
    let catalog = imgstow_catalog::testing::open(&data.join("db")).await;
    let app = App::new(
        catalog.clone(),
        Arc::new(FilesystemStorage::new()),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.join(cache),
            thumbnail_concurrency: 2,
            scan_concurrency: 2,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    app.recover().await.unwrap();
    (app, catalog)
}

/// Decoded pixels of a rendered file, so the comparison does not depend on
/// encoder details.
fn pixels(file: &Path) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("p.v");
    let status = Command::new("vips")
        .arg("copy")
        .arg(file)
        .arg(&raw)
        .env("VIPS_WARNING", "0")
        .status()
        .unwrap();
    assert!(status.success());
    fs::read(raw).unwrap()
}

#[tokio::test]
async fn edits_and_their_history_survive_a_restart() {
    if !tools_present() {
        return;
    }
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let media = tempfile::tempdir().unwrap();
    fs::copy(fixtures.join("exif-full-rot6.jpg"), media.path().join("photo.jpg")).unwrap();
    let original = fs::read(media.path().join("photo.jpg")).unwrap();
    let data = tempfile::tempdir().unwrap();

    // First process: scan, edit three times, undo once.
    let (app, catalog) = start(data.path(), "cache-1").await;
    let library = app.create_library("Photos").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app.get_job(job.id).await.unwrap().status.is_terminal() {
        assert!(Instant::now() < deadline, "scan did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(app.get_job(job.id).await.unwrap().status, JobStatus::Succeeded);
    let photo = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 10)
        .await
        .unwrap()
        .items[0]
        .id;

    let variant = app.create_edit_variant(photo, "Edit", None).await.unwrap();
    let mut first = EditRecipe::default();
    first.light.exposure = 0.5;
    let mut second = first.clone();
    second.geometry.quarter_turns = 1;
    second.color.saturation = -100.0;
    let mut third = second.clone();
    third.light.contrast = 40.0;
    let v = app.save_edit(variant.id, variant.revision, &first).await.unwrap();
    let v = app.save_edit(v.id, v.revision, &second).await.unwrap();
    let v = app.save_edit(v.id, v.revision, &third).await.unwrap();
    let before = app.step_edit(v.id, v.revision, EditStep::Undo).await.unwrap();
    assert_eq!(
        (before.head, before.latest, before.recipe.clone()),
        (2, 3, second.clone())
    );
    let shown_before = pixels(&app.preview(photo, false).await.unwrap());
    drop(app);
    catalog.shutdown().await;
    drop(catalog);

    // Second process on the same data, with an empty cache.
    let (app, _catalog) = start(data.path(), "cache-2").await;
    let variants = app.edit_variants(photo).await.unwrap();
    assert_eq!(variants.len(), 1);
    let after = &variants[0];
    assert_eq!(after.name, "Edit");
    assert_eq!((after.head, after.latest, after.oldest), (2, 3, 1));
    assert_eq!(after.recipe, second, "the recipe in effect is the same");
    assert_eq!(after.revision, before.revision, "the concurrency token is kept");
    assert!(after.edited);
    let shown_after = app.preview(photo, false).await.unwrap();
    assert!(shown_after.starts_with(data.path().join("cache-2")), "rendered anew");
    assert_eq!(pixels(&shown_after), shown_before, "the same pixels after the restart");

    // The history continues: redo, then undo back to the unedited picture.
    let v = app.step_edit(after.id, after.revision, EditStep::Redo).await.unwrap();
    assert_eq!(v.recipe, third);
    let v = app.step_edit(v.id, v.revision, EditStep::Undo).await.unwrap();
    let v = app.step_edit(v.id, v.revision, EditStep::Undo).await.unwrap();
    assert_eq!(v.recipe, first);
    let v = app.step_edit(v.id, v.revision, EditStep::Undo).await.unwrap();
    assert_eq!(v.head, 0);
    assert!(!v.edited);
    assert!(
        app.step_edit(v.id, v.revision, EditStep::Undo).await.is_err(),
        "nothing left to undo"
    );
    assert_eq!(
        pixels(&app.preview(photo, false).await.unwrap()),
        pixels(&app.preview(photo, true).await.unwrap()),
        "unedited again: the edited view is the original's"
    );

    assert_eq!(
        fs::read(media.path().join("photo.jpg")).unwrap(),
        original,
        "original byte-identical"
    );
}
