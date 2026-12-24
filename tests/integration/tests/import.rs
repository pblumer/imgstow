//! Imports into a managed folder with the real catalog and file system
//! provider (LIB-01.2, IMP-01, CAT-05): plan (dry run), copy with the per-file
//! journal, duplicates, name collisions, and recovery after a crash in every
//! journal state. Metadata comes from the file time (stand-in reader).

use async_trait::async_trait;
use imgstow_application::model::{
    ExtractedMetadata, Import, ImportAction, ImportItemState, ImportLayout, ImportStatus, Job, PageStart,
    TimelineFilter, ToolStatus,
};
use imgstow_application::ports::{CatalogRepository, MetadataReader, StorageProvider, ThumbnailRenderer};
use imgstow_application::smart::SmartRule;
use imgstow_application::{App, AppConfig, AppError, AppResult, FolderPolicy};
use imgstow_domain::{AccessMode, Availability, ImportId, JobStatus, LibraryId, MediaFormat, StorageRootId};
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

struct Env {
    data: tempfile::TempDir,
    dirs: tempfile::TempDir,
    catalog: Arc<dyn CatalogRepository>,
    app: App,
    library: LibraryId,
    managed: StorageRootId,
}

impl Env {
    fn source(&self) -> PathBuf {
        self.dirs.path().join("card")
    }
    fn target(&self) -> PathBuf {
        self.dirs.path().join("Library")
    }
    /// A second process on the same catalog (as after a restart).
    fn restart(&self) -> App {
        app_on(self.catalog.clone(), self.data.path())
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
            upload_dir: Some(data.join("uploads")),
        },
    )
}

/// Files with a modification time in mid-March or mid-July 2024 (local time
/// zone safe), so the layout `YYYY/MM` is predictable.
fn put(base: &Path, rel: &str, content: &[u8], month: u32) {
    let path = base.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, content).unwrap();
    let day = time::Date::from_calendar_date(2024, time::Month::try_from(month as u8).unwrap(), 15).unwrap();
    let at = day.with_hms(12, 0, 0).unwrap().assume_utc();
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::from(at)).unwrap();
}

async fn env() -> Env {
    let data = tempfile::tempdir().unwrap();
    let dirs = tempfile::tempdir().unwrap();
    let catalog = imgstow_catalog::testing::open(&data.path().join("db")).await;
    let app = app_on(catalog.clone(), data.path());
    let library = app.create_library("Family").await.unwrap().id;
    let target = dirs.path().join("Library");
    let managed = app.add_managed_folder(library, target.to_str().unwrap()).await.unwrap();
    assert_eq!(managed.access_mode, AccessMode::ReadWrite);
    assert!(target.join(".imgstow/staging").is_dir(), "work area prepared");
    Env {
        data,
        dirs,
        catalog,
        app,
        library,
        managed: managed.id,
    }
}

/// Every visible file below `dir` (the hidden work area left out): path -> (bytes, mtime).
fn snapshot(dir: &Path) -> BTreeMap<String, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let meta = fs::symlink_metadata(e.path()).unwrap();
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                let rel = e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(rel, (fs::read(e.path()).unwrap(), meta.modified().unwrap()));
            }
        }
    }
    out
}

fn staging_files(env: &Env) -> usize {
    fs::read_dir(env.target().join(".imgstow/staging")).unwrap().count()
}

async fn wait(app: &App, job: imgstow_domain::JobId) -> Job {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let job = app.get_job(job).await.unwrap();
        if job.status.is_terminal() {
            return job;
        }
        assert!(Instant::now() < deadline, "job did not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn plan(env: &Env, layout: ImportLayout) -> Import {
    let import = env
        .app
        .create_import(env.library, env.source().to_str().unwrap(), env.managed, layout)
        .await
        .unwrap();
    assert_eq!(import.status, ImportStatus::Planning);
    let job = wait(&env.app, import.plan_job_id.unwrap()).await;
    assert!(
        matches!(job.status, JobStatus::Succeeded | JobStatus::CompletedWithErrors),
        "{job:?}"
    );
    env.app.get_import(import.id).await.unwrap()
}

async fn copy(app: &App, id: ImportId) -> (Import, Job) {
    let started = app.start_import(id).await.unwrap();
    assert_eq!(started.status, ImportStatus::Copying);
    let job = wait(app, started.copy_job_id.unwrap()).await;
    (app.get_import(id).await.unwrap(), job)
}

async fn library_total(env: &Env) -> u64 {
    env.app
        .list_assets(env.library, TimelineFilter::default(), PageStart::Beginning, 500)
        .await
        .unwrap()
        .total
        .unwrap()
}

#[tokio::test]
async fn plan_then_copy_keeps_the_source_and_skips_duplicates() {
    let env = env().await;
    let src = env.source();
    put(&src, "DCIM/IMG_1.jpg", b"one", 3);
    put(&src, "DCIM/IMG_2.jpg", b"two", 3);
    put(&src, "DCIM/copy/IMG_2.jpg", b"two", 3); // same content: duplicate within the import
    put(&src, "DCIM/MOV_3.mp4", b"three", 7);
    put(&src, "notes.txt", b"not media", 7);
    let before = snapshot(&src);

    let import = plan(&env, ImportLayout::YearMonth).await;
    let s = &import.summary;
    assert_eq!((s.files, s.photos, s.videos), (4, 3, 1), "{s:?}");
    assert_eq!((s.to_copy, s.duplicates, s.renamed, s.unreadable), (3, 1, 0, 0));
    assert_eq!(s.copy_bytes, 3 + 3 + 5);
    assert_eq!(s.formats[0].count, 3, "jpeg first");
    // The dry run wrote nothing.
    assert!(snapshot(&env.target()).is_empty());
    assert_eq!(library_total(&env).await, 0);
    let planned = env
        .app
        .import_items(import.id, Some(ImportAction::Copy), None, 100)
        .await
        .unwrap();
    let targets: Vec<_> = planned.iter().map(|i| i.target_path.clone().unwrap()).collect();
    assert_eq!(targets, ["2024/03/IMG_1.jpg", "2024/03/IMG_2.jpg", "2024/07/MOV_3.mp4"]);

    let (done, job) = copy(&env.app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!(done.status, ImportStatus::Finished);
    assert_eq!((done.summary.committed, done.summary.failed), (3, 0));
    assert_eq!((job.added, job.unchanged), (3, 1));

    // Source byte-identical with the same times; copies identical with the
    // original modification time; nothing left in staging.
    assert_eq!(snapshot(&src), before);
    let copied = snapshot(&env.target());
    assert_eq!(copied.keys().cloned().collect::<Vec<_>>(), targets);
    assert_eq!(copied["2024/03/IMG_1.jpg"], before["DCIM/IMG_1.jpg"]);
    assert_eq!(staging_files(&env), 0);
    assert_eq!(library_total(&env).await, 3);
    let items = env.app.import_items(import.id, None, None, 100).await.unwrap();
    assert!(
        items
            .iter()
            .all(|i| matches!(i.state, ImportItemState::Committed | ImportItemState::Skipped))
    );

    // Again: everything is already there, nothing is copied.
    let again = plan(&env, ImportLayout::YearMonth).await;
    assert_eq!((again.summary.to_copy, again.summary.duplicates), (0, 4));
    let (again, _) = copy(&env.app, again.id).await;
    assert_eq!(again.status, ImportStatus::Finished);
    assert_eq!(library_total(&env).await, 3);
    assert_eq!(snapshot(&env.target()), copied);

    // A rescan of the managed folder finds every copy cataloged already.
    let scan = env.app.start_scan(env.managed).await.unwrap();
    let scan = wait(&env.app, scan.id).await;
    assert_eq!((scan.added, scan.unchanged, scan.missing), (0, 3, 0), "{scan:?}");
}

#[tokio::test]
async fn taken_names_are_renamed_never_replaced() {
    let env = env().await;
    let src = env.source();
    put(&src, "a/IMG_1.jpg", b"first", 3);
    put(&src, "b/IMG_1.jpg", b"second", 3);
    put(&src, "c/img_1.JPG", b"third", 3); // differs only by case
    // A file placed in the managed folder by someone else.
    put(&env.target(), "2024/03/IMG_1 (2).jpg", b"foreign", 3);

    let import = plan(&env, ImportLayout::YearMonth).await;
    assert_eq!((import.summary.to_copy, import.summary.renamed), (3, 2));
    let targets: Vec<_> = env
        .app
        .import_items(import.id, None, None, 100)
        .await
        .unwrap()
        .into_iter()
        .map(|i| (i.target_path.unwrap(), i.renamed))
        .collect();
    assert_eq!(
        targets,
        [
            ("2024/03/IMG_1.jpg".to_owned(), false),
            ("2024/03/IMG_1 (3).jpg".to_owned(), true),
            ("2024/03/img_1 (4).JPG".to_owned(), true),
        ]
    );
    // Another file takes a planned name before the copy starts.
    put(&env.target(), "2024/03/IMG_1.jpg", b"late", 3);
    let (done, job) = copy(&env.app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!(done.summary.committed, 3);
    let files = snapshot(&env.target());
    assert_eq!(files["2024/03/IMG_1.jpg"].0, b"late", "never replaced");
    assert_eq!(files["2024/03/IMG_1 (2).jpg"].0, b"foreign", "never replaced");
    assert_eq!(files.len(), 5);
}

#[tokio::test]
async fn managed_folders_and_sources_are_checked() {
    let env = env().await;
    let app = &env.app;
    // Not empty: no mixing with existing files.
    let used = env.dirs.path().join("used");
    put(&used, "x.jpg", b"x", 3);
    let err = app
        .add_managed_folder(env.library, used.to_str().unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Conflict(_)), "{err}");
    // Inside the existing managed folder: overlap.
    let inner = env.target().join("sub");
    let err = app
        .add_managed_folder(env.library, inner.to_str().unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Conflict(_)), "{err}");
    assert!(!inner.exists(), "nothing created on refusal");
    // Parent missing.
    let err = app
        .add_managed_folder(env.library, env.dirs.path().join("no/such").to_str().unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::NotFound(_)), "{err}");

    // A referenced folder is never a target.
    put(&env.source(), "IMG_1.jpg", b"one", 3);
    let referenced = app
        .add_referenced_folder(env.library, used.to_str().unwrap())
        .await
        .unwrap();
    let err = app
        .create_import(
            env.library,
            env.source().to_str().unwrap(),
            referenced.id,
            ImportLayout::Flat,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)), "{err}");
    // The source must not overlap the target.
    let err = app
        .create_import(
            env.library,
            env.target().to_str().unwrap(),
            env.managed,
            ImportLayout::Flat,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)), "{err}");
    // The storage adapter refuses writes below a referenced root.
    let storage = FilesystemStorage::new();
    let err = storage
        .stage_copy(
            &referenced,
            &imgstow_domain::RelativeMediaPath::new("x.jpg").unwrap(),
            &referenced,
            "0190f8a4-0000-7000-8000-000000000000",
        )
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)), "{err}");

    // A discarded plan cannot be started; a plan cannot be discarded twice.
    let import = plan(&env, ImportLayout::Flat).await;
    app.discard_import(import.id).await.unwrap();
    assert!(matches!(app.start_import(import.id).await, Err(AppError::Conflict(_))));
    assert!(matches!(
        app.discard_import(import.id).await,
        Err(AppError::Conflict(_))
    ));
    assert!(app.list_imports(env.library).await.unwrap().is_empty());
}

/// Crash injection: the journal of four files is left in every state a crash
/// can leave behind, then a new process recovers and the copy is continued.
#[tokio::test]
async fn copy_recovers_from_a_crash_in_every_journal_state() {
    let env = env().await;
    let src = env.source();
    for (n, name) in ["A.jpg", "B.jpg", "C.jpg", "D.jpg", "E.jpg"].iter().enumerate() {
        put(&src, name, format!("content {n}").as_bytes(), 3);
    }
    let import = plan(&env, ImportLayout::Flat).await;
    assert_eq!(import.summary.to_copy, 5);

    // Simulate a copy job that died: drive the journal by hand.
    let catalog: Arc<dyn CatalogRepository> = env.catalog.clone();
    let storage = FilesystemStorage::new();
    let target = catalog.get_storage_root(env.managed).await.unwrap().unwrap();
    let source = imgstow_application::model::StorageRoot {
        // The canonical path the import stored (temp dirs are links on macOS).
        location: import.source.clone(),
        access_mode: AccessMode::ReadOnly,
        ..target.clone()
    };
    let job = Job {
        id: imgstow_domain::JobId::new(),
        kind: imgstow_application::model::JobKind::Import,
        library_id: env.library,
        storage_root_id: Some(env.managed),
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
        .set_import_status(import.id, ImportStatus::Copying, None, Some(job.id), None)
        .await
        .unwrap();
    let items = catalog.pending_import_items(import.id, None, 10).await.unwrap();
    let staging = |i: usize| items[i].id.to_string();
    // A: crashed while copying -> a partial staging file, journal "planned".
    fs::write(
        env.target().join(format!(".imgstow/staging/{}.part", staging(0))),
        b"cont",
    )
    .unwrap();
    // B: copied and verified -> "staged".
    storage
        .stage_copy(&source, &items[1].source_path, &target, &staging(1))
        .await
        .unwrap();
    catalog
        .set_import_item_state(import.id, 1, ImportItemState::Staged, None)
        .await
        .unwrap();
    // C: published at the target, catalog entry missing -> "published".
    storage
        .stage_copy(&source, &items[2].source_path, &target, &staging(2))
        .await
        .unwrap();
    storage
        .publish_staged(&target, &staging(2), &items[2].target_path)
        .await
        .unwrap();
    catalog
        .set_import_item_state(import.id, 2, ImportItemState::Published, None)
        .await
        .unwrap();
    // D: "published", but the file is gone (removed by someone meanwhile).
    catalog
        .set_import_item_state(import.id, 3, ImportItemState::Published, None)
        .await
        .unwrap();
    // E: untouched ("planned").
    assert_eq!(library_total(&env).await, 0);

    // Restart: recovery brings every file to a consistent state.
    let app = env.restart();
    app.recover().await.unwrap();
    let recovered = app.get_import(import.id).await.unwrap();
    assert_eq!(recovered.status, ImportStatus::Planned, "{recovered:?}");
    assert!(recovered.message.unwrap().contains("interrupted"));
    assert_eq!(staging_files(&env), 0, "partial and staged copies removed");
    assert_eq!(recovered.summary.committed, 1, "C entered after verification");
    assert_eq!(library_total(&env).await, 1);
    let stale = app.get_job(job.id).await.unwrap();
    assert_eq!(stale.status, JobStatus::Interrupted, "the dead job is marked");

    // Continue: the rest is copied, nothing twice.
    let (done, job) = copy(&app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!((done.status, done.summary.committed), (ImportStatus::Finished, 5));
    let files = snapshot(&env.target());
    assert_eq!(
        files.keys().cloned().collect::<Vec<_>>(),
        ["A.jpg", "B.jpg", "C.jpg", "D.jpg", "E.jpg"]
    );
    for (name, (bytes, _)) in &files {
        assert_eq!(bytes, &fs::read(src.join(name)).unwrap());
    }
    assert_eq!(library_total(&env).await, 5);
    assert_eq!(staging_files(&env), 0);
}

#[tokio::test]
async fn a_plan_interrupted_by_a_crash_is_dropped() {
    let env = env().await;
    put(&env.source(), "IMG_1.jpg", b"one", 3);
    let import = plan(&env, ImportLayout::Flat).await;
    let catalog: Arc<dyn CatalogRepository> = env.catalog.clone();
    catalog
        .set_import_status(import.id, ImportStatus::Planning, None, None, None)
        .await
        .unwrap();
    let app = env.restart();
    app.recover().await.unwrap();
    let after = app.get_import(import.id).await.unwrap();
    assert_eq!(after.status, ImportStatus::Failed);
    assert_eq!(after.summary.files, 0, "plan items dropped");
    assert!(matches!(app.start_import(import.id).await, Err(AppError::Conflict(_))));
    app.discard_import(import.id).await.unwrap();
    assert!(snapshot(&env.target()).is_empty());
}

#[tokio::test]
async fn smart_albums_find_media_by_import_source() {
    let env = env().await;
    let card = env.source();
    let phone = env.dirs.path().join("phone");
    put(&card, "DCIM/IMG_1.jpg", b"one", 3);
    put(&card, "DCIM/IMG_2.jpg", b"two", 3);
    put(&phone, "IMG_3.jpg", b"three", 4);
    put(&phone, "IMG_1.jpg", b"one", 4); // already imported from the card
    let first = plan(&env, ImportLayout::YearMonth).await;
    copy(&env.app, first.id).await;
    let second = env
        .app
        .create_import(
            env.library,
            phone.to_str().unwrap(),
            env.managed,
            ImportLayout::YearMonth,
        )
        .await
        .unwrap();
    wait(&env.app, second.plan_job_id.unwrap()).await;
    copy(&env.app, second.id).await;

    // The sources with the media they brought, most recent first.
    let facets = env.app.facets(env.library).await.unwrap();
    let sources: Vec<_> = facets
        .import_sources
        .iter()
        .map(|s| (s.source.clone(), s.count))
        .collect();
    let (card_source, phone_source) = (first.source.clone(), second.source.clone());
    assert_eq!(sources, vec![(phone_source.clone(), 1), (card_source.clone(), 2)]);

    let rule = |sources: Vec<String>| SmartRule {
        import_sources: sources,
        ..SmartRule::default()
    };
    let count = |r: SmartRule| {
        let app = &env.app;
        async move { app.preview_rule(env.library, r, None).await.unwrap().count }
    };
    assert_eq!(count(rule(vec![card_source.clone()])).await, 2);
    assert_eq!(
        count(rule(vec![phone_source.clone()])).await,
        1,
        "duplicates are not counted"
    );
    assert_eq!(count(rule(vec![card_source.clone(), phone_source.clone()])).await, 3);
    assert_eq!(count(rule(vec!["/nowhere".into()])).await, 0);
    let bad = env.app.preview_rule(env.library, rule(vec![String::new()]), None).await;
    assert!(matches!(bad, Err(AppError::InvalidInput(_))), "{bad:?}");

    // As a smart album, and combined with other criteria.
    let smart = env
        .app
        .create_smart_album(env.library, "Von der Karte", rule(vec![card_source.clone()]))
        .await
        .unwrap();
    let filter = TimelineFilter {
        smart_album: Some(smart.id),
        ..TimelineFilter::default()
    };
    let page = env
        .app
        .list_assets(env.library, filter, PageStart::Beginning, 10)
        .await
        .unwrap();
    assert_eq!(page.total, Some(2));
    let mut combined = rule(vec![card_source.clone()]);
    combined.min_rating = Some(1);
    assert_eq!(count(combined).await, 0);

    // Media in the trash leave the facet count.
    let trashed = page.items[0].id;
    env.app.trash_assets(env.library, vec![trashed]).await.unwrap();
    let facets = env.app.facets(env.library).await.unwrap();
    assert_eq!(
        facets
            .import_sources
            .iter()
            .find(|s| s.source == card_source)
            .map(|s| s.count),
        Some(1)
    );
}

#[tokio::test]
async fn nothing_is_written_into_a_folder_that_is_not_the_managed_one() {
    let env = env().await;
    put(&env.source(), "DCIM/a.jpg", b"photo a", 1);
    let import = plan(&env, ImportLayout::YearMonth).await;
    assert!(
        env.target().join(".imgstow/root-id").is_file(),
        "marker written at setup"
    );

    // The drive is not connected: an empty folder sits where the library was.
    let away = env.dirs.path().join("Library-on-the-drive");
    fs::rename(env.target(), &away).unwrap();
    fs::create_dir(env.target()).unwrap();
    let refused = env.app.start_import(import.id).await;
    assert!(matches!(refused, Err(AppError::Unavailable(_))), "{refused:?}");
    assert_eq!(fs::read_dir(env.target()).unwrap().count(), 0, "nothing written");
    let root = env.app.list_storage_roots(env.library).await.unwrap();
    let managed = root.iter().find(|r| r.id == env.managed).unwrap();
    assert_eq!(managed.availability, Availability::Offline);

    // Another library's folder mounted at the same place is refused too.
    fs::remove_dir(env.target()).unwrap();
    fs::rename(&away, env.target()).unwrap();
    fs::write(
        env.target().join(".imgstow/root-id"),
        "01a28db0-0000-7000-8000-000000000000\n",
    )
    .unwrap();
    let refused = env.app.start_import(import.id).await;
    assert!(matches!(refused, Err(AppError::Unavailable(_))), "{refused:?}");

    // A folder set up before markers existed is adopted, and the copy runs.
    fs::remove_file(env.target().join(".imgstow/root-id")).unwrap();
    let (done, job) = copy(&env.app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!(done.summary.committed, 1);
    let marker = fs::read_to_string(env.target().join(".imgstow/root-id")).unwrap();
    assert_eq!(marker.trim(), env.managed.to_string());
    let roots = env.app.list_storage_roots(env.library).await.unwrap();
    let managed = roots.iter().find(|r| r.id == env.managed).unwrap();
    assert_eq!(managed.availability, Availability::Online, "online again");
}

/// Ids and managed paths of the library's media (trash included), by file name.
async fn media_by_name(env: &Env) -> BTreeMap<String, (imgstow_domain::AssetId, PathBuf)> {
    let mut out = BTreeMap::new();
    for trash in [false, true] {
        let filter = TimelineFilter {
            trash,
            ..TimelineFilter::default()
        };
        let page = env
            .app
            .list_assets(env.library, filter, PageStart::Beginning, 500)
            .await
            .unwrap();
        for item in page.items {
            let detail = env.app.get_asset(item.id).await.unwrap();
            let rel = detail.locations[0].relative_path.clone();
            let name = rel.rsplit('/').next().unwrap().to_owned();
            out.insert(name, (item.id, env.target().join(rel)));
        }
    }
    out
}

#[tokio::test]
async fn removing_for_good_can_delete_managed_files_through_the_journal() {
    let env = env().await;
    put(&env.source(), "DCIM/a.jpg", b"photo a", 1);
    put(&env.source(), "DCIM/b.jpg", b"photo b", 2);
    put(&env.source(), "DCIM/c.jpg", b"photo c", 3);
    put(&env.source(), "DCIM/d.jpg", b"photo d", 4);
    let source_before = snapshot(&env.source());
    let import = plan(&env, ImportLayout::YearMonth).await;
    let (_, job) = copy(&env.app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded);
    let media = media_by_name(&env).await;
    let ids: Vec<_> = media.values().map(|(id, _)| *id).collect();
    env.app.trash_assets(env.library, ids.clone()).await.unwrap();

    // The preview names what would happen to files.
    let preview = env.app.purge_preview(env.library, None).await.unwrap();
    assert_eq!(
        (preview.media, preview.managed_files, preview.referenced_files),
        (4, 4, 0)
    );
    assert_eq!(preview.managed_bytes, 28);

    // Without the option nothing is deleted (and the retention purge never deletes).
    let (a, a_path) = media["a.jpg"].clone();
    let removed = env.app.purge_assets(env.library, vec![a], false).await.unwrap();
    assert_eq!((removed.changed, removed.files_deleted), (1, 0));
    assert!(a_path.exists());

    // b: deleted with the medium. c: changed since it was cataloged, kept.
    let (b, b_path) = media["b.jpg"].clone();
    let (c, c_path) = media["c.jpg"].clone();
    fs::write(&c_path, b"edited by another program").unwrap();
    let removed = env.app.purge_assets(env.library, vec![b, c], true).await.unwrap();
    assert_eq!(
        (
            removed.changed,
            removed.files_deleted,
            removed.files_kept,
            removed.files_failed
        ),
        (2, 1, 1, 0)
    );
    assert!(!b_path.exists());
    assert!(c_path.exists(), "a changed file is never deleted");

    // d: the folder is not the registered one any more: nothing is deleted and
    // the medium stays in the trash.
    let (_, d_path) = media["d.jpg"].clone();
    let marker = env.target().join(".imgstow/root-id");
    let original_marker = fs::read_to_string(&marker).unwrap();
    fs::write(&marker, "another-root\n").unwrap();
    let removed = env.app.empty_trash(env.library, true).await.unwrap();
    assert_eq!((removed.changed, removed.files_failed), (0, 1));
    assert!(d_path.exists());
    assert_eq!(env.app.purge_preview(env.library, None).await.unwrap().media, 1);

    // With the right folder back, emptying the trash deletes it.
    fs::write(&marker, original_marker).unwrap();
    let removed = env.app.empty_trash(env.library, true).await.unwrap();
    assert_eq!((removed.changed, removed.files_deleted), (1, 1));
    assert!(!d_path.exists());

    // The journal holds every decision; the source was never touched.
    let rows: Vec<(String, String)> = journal(&env).await;
    assert_eq!(
        rows,
        vec![
            ("b.jpg".into(), "deleted".into()),
            ("c.jpg".into(), "kept".into()),
            ("d.jpg".into(), "failed".into()),
            ("d.jpg".into(), "deleted".into()),
        ]
    );
    assert_eq!(snapshot(&env.source()), source_before);
}

/// The deletion journal as (file name, state), oldest first.
async fn journal(env: &Env) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = env
        .app
        .file_deletions(env.library, 100)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.relative_path.rsplit('/').next().unwrap().to_owned(), e.state))
        .collect();
    rows.reverse();
    rows
}

#[tokio::test]
async fn the_integrity_report_finds_problems_and_changes_nothing() {
    use imgstow_application::model::FindingKind;
    let env = env().await;
    for (i, name) in ["a", "b", "c", "d", "e"].iter().enumerate() {
        put(
            &env.source(),
            &format!("DCIM/{name}.jpg"),
            format!("photo {name}").as_bytes(),
            i as u32 + 1,
        );
    }
    let import = plan(&env, ImportLayout::Flat).await;
    let (_, job) = copy(&env.app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded);
    let media = media_by_name(&env).await;

    // A clean library has nothing to report.
    let check = env.app.start_integrity_check(env.library, true).await.unwrap();
    let done = wait(&env.app, check.id).await;
    assert_eq!(done.status, JobStatus::Succeeded, "{:?}", done.message);
    assert!(
        env.app
            .integrity_report(check.id, None, 100)
            .await
            .unwrap()
            .findings
            .is_empty()
    );

    // a: gone (its source copy is not a library folder: no other copy).
    fs::remove_file(&media["a.jpg"].1).unwrap();
    // b: edited by another program.
    fs::write(&media["b.jpg"].1, b"edited elsewhere, longer").unwrap();
    // c: same size and time, other content (bit rot).
    let c = &media["c.jpg"].1;
    let time = fs::metadata(c).unwrap().modified().unwrap();
    fs::write(c, b"photo X").unwrap();
    fs::File::options()
        .write(true)
        .open(c)
        .unwrap()
        .set_modified(time)
        .unwrap();
    // An unknown media file next to them.
    fs::write(env.target().join("stray.jpg"), b"not cataloged").unwrap();
    let before = snapshot(&env.target());
    let assets_before = library_total(&env).await;

    let check = env.app.start_integrity_check(env.library, true).await.unwrap();
    let done = wait(&env.app, check.id).await;
    assert_eq!(done.status, JobStatus::CompletedWithErrors);
    let report = env.app.integrity_report(check.id, None, 100).await.unwrap();
    let mut found: Vec<(FindingKind, String)> = report
        .findings
        .iter()
        .map(|f| (f.kind, f.relative_path.clone().unwrap_or_default()))
        .map(|(k, p)| (k, p.rsplit('/').next().unwrap().to_owned()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        vec![
            (FindingKind::Missing, "a.jpg".into()),
            (FindingKind::Changed, "b.jpg".into()),
            (FindingKind::Damaged, "c.jpg".into()),
            (FindingKind::Unlisted, "stray.jpg".into()),
        ]
    );
    assert!(report.findings.iter().all(|f| !f.suggestion.is_empty()));
    assert_eq!(report.counts.iter().map(|c| c.count).sum::<u64>(), 4);
    let only_missing = env
        .app
        .integrity_report(check.id, Some(FindingKind::Missing), 100)
        .await
        .unwrap();
    assert_eq!(only_missing.findings.len(), 1);

    // Without content verification the damaged file is not read.
    let quick = env.app.start_integrity_check(env.library, false).await.unwrap();
    wait(&env.app, quick.id).await;
    let report = env.app.integrity_report(quick.id, None, 100).await.unwrap();
    assert!(report.findings.iter().all(|f| f.kind != FindingKind::Damaged));

    // Another drive mounted at the managed folder's place: files are not compared.
    let marker = env.target().join(".imgstow/root-id");
    let original = fs::read_to_string(&marker).unwrap();
    fs::write(&marker, "another-root\n").unwrap();
    let foreign = env.app.start_integrity_check(env.library, false).await.unwrap();
    wait(&env.app, foreign.id).await;
    let report = env.app.integrity_report(foreign.id, None, 100).await.unwrap();
    let kinds: Vec<_> = report.findings.iter().map(|f| f.kind).collect();
    assert_eq!(kinds, vec![FindingKind::ForeignFolder]);
    fs::write(&marker, original).unwrap();

    // Nothing was changed: not the files, not the catalog.
    assert_eq!(snapshot(&env.target()), before);
    assert_eq!(library_total(&env).await, assets_before);
}

#[tokio::test]
async fn uploaded_files_are_imported_like_any_source() {
    use imgstow_application::AppError;
    let env = env().await;
    // One file is in the library already (duplicate), two are new.
    put(&env.source(), "DCIM/known.jpg", b"known photo", 1);
    let import = plan(&env, ImportLayout::Flat).await;
    copy(&env.app, import.id).await;

    let upload = env.app.create_upload(env.library, env.managed).await.unwrap();
    let mut stored = Vec::new();
    for (name, content) in [
        ("IMG_1.jpg", &b"first upload"[..]),
        ("IMG_1.jpg", b"same name, other photo"),
        ("again.jpg", b"known photo"),
    ] {
        let mut writer = env
            .app
            .upload_file(upload.id, name, Some(content.len() as u64))
            .await
            .unwrap();
        for chunk in content.chunks(5) {
            writer.write(chunk).await.unwrap();
        }
        stored.push(writer.finish().await.unwrap().name);
    }
    assert_eq!(stored, ["IMG_1.jpg", "IMG_1 (2).jpg", "again.jpg"]);

    // Refused: not media, a path, more bytes than announced; nothing is left behind.
    assert!(matches!(
        env.app.upload_file(upload.id, "notes.txt", None).await,
        Err(AppError::Unsupported(_))
    ));
    assert!(env.app.upload_file(upload.id, "../x.jpg", None).await.is_err());
    let mut writer = env.app.upload_file(upload.id, "big.jpg", Some(3)).await.unwrap();
    assert!(writer.write(b"four").await.is_err());
    drop(writer);
    let staged = env
        .data
        .path()
        .join("uploads")
        .join(upload.id.to_string())
        .join("files");
    let mut names: Vec<String> = fs::read_dir(&staged)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["IMG_1 (2).jpg", "IMG_1.jpg", "again.jpg"]);

    // The ordinary import: the duplicate is skipped, the rest copied and verified.
    let import = env.app.import_upload(upload.id, ImportLayout::Flat).await.unwrap();
    wait(&env.app, import.plan_job_id.unwrap()).await;
    let planned = env.app.get_import(import.id).await.unwrap();
    assert_eq!((planned.summary.to_copy, planned.summary.duplicates), (2, 1));
    assert!(env.app.upload_file(upload.id, "late.jpg", None).await.is_err());
    let (done, job) = copy(&env.app, import.id).await;
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(done.summary.committed, 2);
    assert_eq!(library_total(&env).await, 3);

    // Once the import is finished, the staged files are removed.
    assert_eq!(env.app.clean_uploads(time::OffsetDateTime::now_utc()).await.unwrap(), 1);
    assert!(!staged.exists());

    // An upload that is never imported is removed after a day.
    let abandoned = env.app.create_upload(env.library, env.managed).await.unwrap();
    let now = time::OffsetDateTime::now_utc();
    assert_eq!(env.app.clean_uploads(now).await.unwrap(), 0);
    assert_eq!(env.app.clean_uploads(now + time::Duration::hours(25)).await.unwrap(), 1);
    assert!(env.app.get_upload(abandoned.id).await.is_err());
}

/// `IMGSTOW_TEST_SMALL_VOLUME` names the root of an empty volume smaller than
/// the reserve of 256 MB (CI on Windows; on Linux a tmpfs in a user namespace).
#[tokio::test]
async fn nothing_is_started_on_a_volume_that_is_nearly_full() {
    let Some(volume) = std::env::var_os("IMGSTOW_TEST_SMALL_VOLUME") else {
        eprintln!("skipped: IMGSTOW_TEST_SMALL_VOLUME is not set");
        return;
    };
    let volume = Path::new(&volume);
    let mut env = env().await;
    put(&env.source(), "IMG_1.jpg", b"one", 3);
    let small = volume.join("Library");
    env.managed = env
        .app
        .add_managed_folder(env.library, small.to_str().unwrap())
        .await
        .unwrap()
        .id;
    let import = plan(&env, ImportLayout::YearMonth).await;
    let refused = env.app.start_import(import.id).await;
    assert!(
        matches!(&refused, Err(AppError::Conflict(m)) if m.contains("not enough free space")),
        "{refused:?}"
    );
    eprintln!("{}", refused.unwrap_err());
    assert!(snapshot(&small).is_empty(), "nothing was copied");
    assert_eq!(
        env.app.get_import(import.id).await.unwrap().status,
        ImportStatus::Planned,
        "it can be started once there is room"
    );

    let exports = volume.join("Exports");
    fs::create_dir(&exports).unwrap();
    let refused = env
        .app
        .start_export(env.library, exports.to_str().unwrap(), false, true)
        .await;
    assert!(
        matches!(&refused, Err(AppError::Conflict(m)) if m.contains("not enough free space")),
        "{refused:?}"
    );
    eprintln!("{}", refused.unwrap_err());
    assert_eq!(fs::read_dir(&exports).unwrap().count(), 0, "no partial export is left");
}
