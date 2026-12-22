//! Applying an imgstow export to another library (LIB-04.4 roundtrip, ADR
//! 0022): media found by content checksum under other names, the preview,
//! fill and export-wins modes, albums and smart albums, a second application
//! that changes nothing, and refusal of a changed or tampered export.

use async_trait::async_trait;
use imgstow_application::apply_export::ApplyMode;
use imgstow_application::model::{
    AlbumKind, AlbumReorder, AssetChanges, AssetSummary, AssetVersion, ExtractedMetadata, Job, PageStart,
    TimelineFilter, TimelineOrder, ToolStatus,
};
use imgstow_application::ports::CatalogRepository;
use imgstow_application::ports::{MetadataReader, ThumbnailRenderer};
use imgstow_application::smart::SmartRule;
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_domain::{Flag, JobId, JobStatus, LibraryId, MediaFormat, TagPath};
use imgstow_storage::FilesystemStorage;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

fn app_on(catalog: Arc<dyn CatalogRepository>, data: &Path) -> App {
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

async fn library_with(app: &App, name: &str, folder: &Path) -> LibraryId {
    let library = app.create_library(name).await.unwrap().id;
    let root = app
        .add_referenced_folder(library, folder.to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    wait(app, job.id).await;
    library
}

async fn assets(app: &App, library: LibraryId) -> Vec<AssetSummary> {
    app.list_assets(library, TimelineFilter::default(), PageStart::Beginning, 100)
        .await
        .unwrap()
        .items
}

async fn mark(app: &App, library: LibraryId, asset: &AssetSummary, changes: AssetChanges) {
    let result = app
        .update_assets(
            library,
            vec![AssetVersion {
                id: asset.id,
                revision: asset.revision,
            }],
            changes,
        )
        .await
        .unwrap();
    assert_eq!(result.updated.len(), 1);
}

#[tokio::test]
async fn an_export_is_applied_to_another_library_by_content() {
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let (old, new, out) = (
        dirs.path().join("Alt"),
        dirs.path().join("Neu"),
        dirs.path().join("Exports"),
    );
    write(&old, "a.jpg", b"photo a");
    write(&old, "b.jpg", b"photo b");
    write(&old, "c.jpg", b"photo c");
    // The new library has two of the photos under other names, and one more.
    write(&new, "2024/renamed-a.jpg", b"photo a");
    write(&new, "c.jpg", b"photo c");
    write(&new, "d.jpg", b"photo d");
    fs::create_dir_all(&out).unwrap();
    let catalog = imgstow_catalog::testing::open(&data.path().join("db")).await;
    let app = app_on(catalog, data.path());

    // The exported library: marks, tags, albums and a smart album.
    let from = library_with(&app, "Alt", &old).await;
    let items = assets(&app, from).await;
    let by_name = |items: &[AssetSummary], name: &str| items.iter().find(|a| a.file_name == name).unwrap().clone();
    mark(
        &app,
        from,
        &by_name(&items, "a.jpg"),
        AssetChanges {
            rating: Some(4),
            favorite: Some(true),
            flag: Some(Flag::Pick),
            add_tags: vec![TagPath::new("Reisen/Rom").unwrap()],
            ..AssetChanges::default()
        },
    )
    .await;
    mark(
        &app,
        from,
        &by_name(&items, "c.jpg"),
        AssetChanges {
            rating: Some(5),
            ..AssetChanges::default()
        },
    )
    .await;
    let trips = app.create_album(from, None, AlbumKind::Folder, "Ferien").await.unwrap();
    let rome = app
        .create_album(from, Some(trips.id), AlbumKind::Album, "Rom")
        .await
        .unwrap();
    app.change_album_items(
        rome.id,
        vec![by_name(&items, "a.jpg").id, by_name(&items, "c.jpg").id],
        vec![],
    )
    .await
    .unwrap();
    // Manual order c before a, and a as the cover.
    let rome = app
        .reorder_album(
            rome.id,
            AlbumReorder {
                revision: rome.revision,
                items: vec![by_name(&items, "c.jpg").id],
                before: Some(by_name(&items, "a.jpg").id),
            },
        )
        .await
        .unwrap();
    app.update_album(
        rome.id,
        rome.revision,
        None,
        None,
        Some(Some(by_name(&items, "a.jpg").id)),
    )
    .await
    .unwrap();
    app.create_smart_album(
        from,
        "Gute",
        SmartRule {
            min_rating: Some(3),
            ..SmartRule::default()
        },
    )
    .await
    .unwrap();
    let export = app
        .start_export(from, out.to_str().unwrap(), false, false)
        .await
        .unwrap();
    wait(&app, export.job_id).await;
    let export = app.get_export(export.id).await.unwrap();
    let folder = out.join(&export.folder);
    let folder = folder.to_str().unwrap();

    // The receiving library already has the album folder and a rating for c.
    let to = library_with(&app, "Neu", &new).await;
    let items = assets(&app, to).await;
    mark(
        &app,
        to,
        &by_name(&items, "c.jpg"),
        AssetChanges {
            rating: Some(2),
            ..AssetChanges::default()
        },
    )
    .await;
    app.create_album(to, None, AlbumKind::Folder, "ferien").await.unwrap();
    let before_new = fs::read(new.join("c.jpg")).unwrap();

    let preview = app.preview_apply_export(to, folder, ApplyMode::Fill).await.unwrap();
    assert_eq!((preview.records, preview.matched, preview.unmatched), (3, 2, 1));
    assert_eq!(
        (preview.marks_changed, preview.marks_kept, preview.tags_added),
        (1, 1, 1)
    );
    assert_eq!(
        (
            preview.albums_created,
            preview.albums_existing,
            preview.album_items_added
        ),
        (1, 1, 2)
    );
    assert_eq!(preview.smart_albums_created, 1);
    assert_eq!(preview.covers_set, 1);
    assert_eq!(preview.library_name, "Alt");
    // The preview changed nothing.
    assert_eq!(app.list_albums(to).await.unwrap().len(), 1);

    let stale = app.start_apply_export(to, folder, ApplyMode::Fill, "0000").await;
    assert!(matches!(stale, Err(AppError::Conflict(_))), "{stale:?}");

    let job = app
        .start_apply_export(to, folder, ApplyMode::Fill, &preview.manifest_sha256)
        .await
        .unwrap();
    let job = wait(&app, job.id).await;
    assert_eq!(job.status, JobStatus::CompletedWithErrors, "{job:?}");
    let issues = app.job_issues(job.id, 100).await.unwrap();
    assert!(issues.iter().any(|i| i.item == "b.jpg"), "{issues:?}");
    assert!(issues.iter().any(|i| i.item == "c.jpg"), "{issues:?}");

    let items = assets(&app, to).await;
    let a = by_name(&items, "renamed-a.jpg");
    assert_eq!((a.rating, a.favorite, a.flag), (4, true, Flag::Pick));
    assert_eq!(app.get_asset(a.id).await.unwrap().tags, vec!["Reisen/Rom".to_owned()]);
    assert_eq!(by_name(&items, "c.jpg").rating, 2, "fill keeps the library's rating");
    let d = by_name(&items, "d.jpg");
    assert_eq!((d.rating, d.favorite), (0, false));
    let albums = app.list_albums(to).await.unwrap();
    assert_eq!(albums.len(), 2, "the existing folder is reused: {albums:?}");
    let rome = albums.iter().find(|a| a.name == "Rom").unwrap();
    assert_eq!(rome.count, 2);
    assert_eq!(rome.parent_id, albums.iter().find(|a| a.name == "ferien").map(|a| a.id));
    // The album's order and cover came along.
    assert_eq!((rome.cover_id, rome.cover_chosen), (Some(a.id), true));
    let manual = TimelineFilter {
        album: Some(rome.id),
        order: TimelineOrder::Manual,
        ..TimelineFilter::default()
    };
    let order: Vec<_> = app
        .list_assets(to, manual, PageStart::Beginning, 10)
        .await
        .unwrap()
        .items
        .iter()
        .map(|i| i.file_name.clone())
        .collect();
    assert_eq!(order, vec!["c.jpg".to_owned(), "renamed-a.jpg".to_owned()]);
    let smart = app.list_smart_albums(to).await.unwrap();
    assert_eq!(smart.len(), 1);
    assert_eq!(smart[0].rule.min_rating, Some(3));
    assert_eq!(
        fs::read(new.join("c.jpg")).unwrap(),
        before_new,
        "originals are not changed"
    );

    // Applying again changes nothing; export-wins replaces c's rating.
    let again = app.preview_apply_export(to, folder, ApplyMode::Fill).await.unwrap();
    assert_eq!(
        (
            again.marks_changed,
            again.tags_added,
            again.albums_created,
            again.album_items_added
        ),
        (0, 0, 0, 0)
    );
    assert_eq!((again.albums_existing, again.smart_albums_existing), (2, 1));
    assert_eq!(again.covers_set, 0, "the cover is already chosen");
    let wins = app
        .preview_apply_export(to, folder, ApplyMode::ExportWins)
        .await
        .unwrap();
    assert_eq!((wins.marks_changed, wins.marks_kept), (1, 0));
    let job = app
        .start_apply_export(to, folder, ApplyMode::ExportWins, &wins.manifest_sha256)
        .await
        .unwrap();
    wait(&app, job.id).await;
    assert_eq!(by_name(&assets(&app, to).await, "c.jpg").rating, 5);

    // A changed export is refused before anything is applied.
    let albums_json = Path::new(folder).join("albums.json");
    let mut bytes = fs::read(&albums_json).unwrap();
    bytes.push(b' ');
    fs::write(&albums_json, bytes).unwrap();
    let tampered = app.preview_apply_export(to, folder, ApplyMode::Fill).await;
    assert!(matches!(tampered, Err(AppError::InvalidInput(_))), "{tampered:?}");
    let not_export = app
        .preview_apply_export(to, new.to_str().unwrap(), ApplyMode::Fill)
        .await;
    assert!(matches!(not_export, Err(AppError::InvalidInput(_))), "{not_export:?}");
}

/// A full export imported into another library (IMP-04, ADR 0053): the
/// originals are copied after the manifest check, trashed media stay out, a
/// file the manifest does not list is refused, and the organisation follows.
#[tokio::test]
async fn a_full_export_is_imported_with_its_organisation() {
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let (old, out, managed) = (
        dirs.path().join("Alt"),
        dirs.path().join("Exports"),
        dirs.path().join("Library"),
    );
    write(&old, "a.jpg", b"photo a");
    write(&old, "b.jpg", b"photo b");
    write(&old, "gone.jpg", b"photo in the trash");
    fs::create_dir_all(&out).unwrap();
    let catalog = imgstow_catalog::testing::open(&data.path().join("db")).await;
    let app = app_on(catalog, data.path());

    let from = library_with(&app, "Alt", &old).await;
    let items = assets(&app, from).await;
    let by_name = |items: &[AssetSummary], name: &str| items.iter().find(|a| a.file_name == name).unwrap().clone();
    mark(
        &app,
        from,
        &by_name(&items, "a.jpg"),
        AssetChanges {
            rating: Some(4),
            favorite: Some(true),
            add_tags: vec![TagPath::new("Trips/Rome").unwrap()],
            ..AssetChanges::default()
        },
    )
    .await;
    let album = app.create_album(from, None, AlbumKind::Album, "Rome").await.unwrap();
    app.change_album_items(album.id, vec![by_name(&items, "b.jpg").id], vec![])
        .await
        .unwrap();
    app.trash_assets(from, vec![by_name(&items, "gone.jpg").id])
        .await
        .unwrap();
    let export = app.start_export(from, out.to_str().unwrap(), true, true).await.unwrap();
    assert_eq!(wait(&app, export.job_id).await.status, JobStatus::Succeeded);
    let export = app.get_export(export.id).await.unwrap();
    let folder = out.join(&export.folder);
    // A file that is not part of the export.
    let originals = folder.join("originals");
    let first = fs::read_dir(&originals).unwrap().flatten().next().unwrap().path();
    fs::write(first.join("planted.jpg"), b"not exported").unwrap();

    let to = app.create_library("Neu").await.unwrap().id;
    let target = app.add_managed_folder(to, managed.to_str().unwrap()).await.unwrap().id;
    let import = app
        .create_import(
            to,
            folder.to_str().unwrap(),
            target,
            imgstow_application::model::ImportLayout::Flat,
        )
        .await
        .unwrap();
    assert_eq!(import.export.as_ref().unwrap().library_name, "Alt");
    assert_eq!(
        wait(&app, import.plan_job_id.unwrap()).await.status,
        JobStatus::CompletedWithErrors
    );
    let planned = app.get_import(import.id).await.unwrap();
    assert_eq!((planned.summary.to_copy, planned.summary.unreadable), (2, 1));
    assert_eq!(planned.export.as_ref().unwrap().trashed, 1);
    let started = app.start_import(import.id).await.unwrap();
    assert_eq!(
        wait(&app, started.copy_job_id.unwrap()).await.status,
        JobStatus::Succeeded
    );

    // The organisation follows in its own job.
    let deadline = Instant::now() + Duration::from_secs(20);
    let applied = loop {
        let jobs = app.list_jobs(to, 20).await.unwrap();
        if let Some(job) = jobs
            .iter()
            .find(|j| j.kind == imgstow_application::model::JobKind::ApplyExport && j.status.is_terminal())
        {
            break job.clone();
        }
        assert!(Instant::now() < deadline, "the export was not applied");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    // The trashed medium was left out, so the export finds it missing.
    assert_eq!(applied.status, JobStatus::CompletedWithErrors, "{applied:?}");
    assert_eq!((applied.added, applied.missing), (1, 1), "{applied:?}");
    let items = assets(&app, to).await;
    let mut names: Vec<_> = items.iter().map(|a| a.file_name.clone()).collect();
    names.sort();
    assert_eq!(names, ["a.jpg", "b.jpg"]);
    let a = by_name(&items, "a.jpg");
    assert_eq!((a.rating, a.favorite), (4, true));
    let albums = app.list_albums(to).await.unwrap();
    let rome = albums.iter().find(|a| a.name == "Rome").unwrap();
    assert_eq!(rome.count, 1);

    // A metadata export holds no media: refused with a hint.
    let meta = app
        .start_export(from, out.to_str().unwrap(), false, false)
        .await
        .unwrap();
    wait(&app, meta.job_id).await;
    let meta = app.get_export(meta.id).await.unwrap();
    let refused = app
        .create_import(
            to,
            out.join(&meta.folder).to_str().unwrap(),
            target,
            imgstow_application::model::ImportLayout::Flat,
        )
        .await;
    assert!(matches!(refused, Err(AppError::InvalidInput(_))), "{refused:?}");
}

/// Edits travel with an export (LIB-04.4): the recipe of every edited
/// variant is exported and applied like the organisation. A new name is
/// created, an unedited variant of the same name takes the recipe, a
/// differently edited one is kept unless the export wins; applying twice
/// changes nothing, and a recipe this imgstow cannot read is left out.
#[tokio::test]
async fn edits_travel_with_an_export() {
    use imgstow_domain::EditRecipe;
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let (old, new, third, out) = (
        dirs.path().join("Alt"),
        dirs.path().join("Neu"),
        dirs.path().join("Drei"),
        dirs.path().join("Exports"),
    );
    for base in [&old, &new, &third] {
        write(base, "a.jpg", b"photo a");
        write(base, "b.jpg", b"photo b");
        write(base, "c.jpg", b"photo c");
    }
    fs::create_dir_all(&out).unwrap();
    let catalog = imgstow_catalog::testing::open(&data.path().join("db")).await;
    let app = app_on(catalog, data.path());
    let exposure = |value: f32| {
        let mut recipe = EditRecipe::default();
        recipe.light.exposure = value;
        recipe
    };
    let by_name = |items: &[AssetSummary], name: &str| items.iter().find(|a| a.file_name == name).unwrap().id;

    let from = library_with(&app, "Alt", &old).await;
    let items = assets(&app, from).await;
    for (name, variant, value) in [("a.jpg", "Warm", 0.5), ("b.jpg", "Warm", 0.3), ("c.jpg", "Bright", 1.0)] {
        app.create_edit_variant(by_name(&items, name), variant, Some(&exposure(value)))
            .await
            .unwrap();
    }
    // An unedited variant is not exported.
    app.create_edit_variant(by_name(&items, "a.jpg"), "Untouched", None)
        .await
        .unwrap();
    let export = app
        .start_export(from, out.to_str().unwrap(), false, false)
        .await
        .unwrap();
    assert_eq!(wait(&app, export.job_id).await.status, JobStatus::Succeeded);
    let folder = out.join(app.get_export(export.id).await.unwrap().folder);
    let folder = folder.to_str().unwrap();

    let to = library_with(&app, "Neu", &new).await;
    let here = assets(&app, to).await;
    // a: edited differently; b: a variant of the same name (other case), unedited.
    app.create_edit_variant(by_name(&here, "a.jpg"), "Warm", Some(&exposure(-0.5)))
        .await
        .unwrap();
    app.create_edit_variant(by_name(&here, "b.jpg"), "warm", None)
        .await
        .unwrap();
    let variants = async |name: &str| -> Vec<(String, f32, bool)> {
        let mut out: Vec<_> = app
            .edit_variants(by_name(&here, name))
            .await
            .unwrap()
            .into_iter()
            .map(|v| (v.name, v.recipe.light.exposure, v.edited))
            .collect();
        out.sort_by(|x, y| x.0.cmp(&y.0));
        out
    };
    let apply = async |mode: ApplyMode| {
        let preview = app.preview_apply_export(to, folder, mode).await.unwrap();
        let job = app
            .start_apply_export(to, folder, mode, &preview.manifest_sha256)
            .await
            .unwrap();
        wait(&app, job.id).await;
        preview
    };

    let filled = apply(ApplyMode::Fill).await;
    assert_eq!((filled.edits_added, filled.edits_kept), (2, 1));
    assert_eq!(variants("a.jpg").await, [("Warm".into(), -0.5, true)]);
    assert_eq!(variants("b.jpg").await, [("warm".into(), 0.3, true)]);
    assert_eq!(variants("c.jpg").await, [("Bright".into(), 1.0, true)]);

    let won = apply(ApplyMode::ExportWins).await;
    assert_eq!((won.edits_added, won.edits_kept), (1, 0));
    assert_eq!(variants("a.jpg").await, [("Warm".into(), 0.5, true)]);
    let again = apply(ApplyMode::ExportWins).await;
    assert_eq!((again.edits_added, again.edits_kept), (0, 0));

    // A recipe of a newer imgstow (the manifest updated to match): only
    // that edit is left out.
    let dir = Path::new(folder);
    let lines = fs::read_to_string(dir.join("assets.jsonl")).unwrap();
    let lines: Vec<String> = lines
        .lines()
        .map(|line| {
            let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
            if let Some(edit) = record["edits"].as_array_mut().and_then(|e| e.first_mut())
                && edit["name"] == "Bright"
            {
                edit["recipe"] = serde_json::json!({ "version": 99, "sparkle": 1 });
            }
            record.to_string()
        })
        .collect();
    let text = lines.join("\n") + "\n";
    fs::write(dir.join("assets.jsonl"), &text).unwrap();
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    for file in manifest["files"].as_array_mut().unwrap() {
        if file["path"] == "assets.jsonl" {
            file["size"] = text.len().into();
            file["sha256"] = sha256_hex(text.as_bytes()).into();
        }
    }
    fs::write(dir.join("manifest.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    let three = library_with(&app, "Drei", &third).await;
    let preview = app.preview_apply_export(three, folder, ApplyMode::Fill).await.unwrap();
    assert_eq!((preview.matched, preview.edits_added), (3, 2), "{preview:?}");
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}
