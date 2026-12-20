//! Transfers (STO-03, ADR 0049): media copied or moved to other storage keep
//! their asset ID and gain a location; the copy is checked against the
//! cataloged SHA-256; sidecars travel along; a move deletes only managed
//! sources that still match the catalog; referenced folders are never
//! changed; an interrupted transfer is recovered from its journal without
//! duplicates; reads prefer a reachable local copy.

use imgstow_application::model::{ImportLayout, PageStart, TimelineFilter};
use imgstow_application::ports::{CatalogRepository, StorageProvider};
use imgstow_application::s3::{S3RootRequest, Secret};
use imgstow_application::storage_router::StorageRouter;
use imgstow_application::transfer::{TransferItemState, TransferMode, TransferRequest, TransferStatus};
use imgstow_application::{App, AppConfig, AppError, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{AssetId, Availability, JobId, JobStatus, LibraryId, StorageRootId};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use imgstow_storage_s3::testing::{ACCESS_KEY, SECRET_KEY, TestServer};
use imgstow_storage_s3::{S3Options, S3Storage};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Env {
    app: App,
    catalog: Arc<SqliteCatalog>,
    storage: Arc<StorageRouter>,
    server: TestServer,
    library: LibraryId,
    data: tempfile::TempDir,
}

async fn env() -> Env {
    let server = TestServer::start().await;
    server.create_bucket("family").await;
    let data = tempfile::tempdir().unwrap();
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let s3 = Arc::new(S3Storage::new(S3Options::new(
        data.path().join("secrets"),
        data.path().join("cache/originals"),
    )));
    let storage = Arc::new(StorageRouter::new(Arc::new(FilesystemStorage::new())).with_s3(s3));
    let app = App::new(
        catalog.clone(),
        storage.clone(),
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
    Env {
        app,
        catalog,
        storage,
        server,
        library,
        data,
    }
}

fn put(base: &Path, rel: &str, bytes: &[u8]) {
    let path = base.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Path -> bytes of every file below `dir`.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

async fn wait(app: &App, job: JobId) -> imgstow_application::model::Job {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let j = app.get_job(job).await.unwrap();
        if j.status.is_terminal() {
            return j;
        }
        assert!(Instant::now() < deadline, "job did not finish: {j:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

impl Env {
    async fn ids(&self) -> BTreeMap<String, AssetId> {
        let page = self
            .app
            .list_assets(self.library, TimelineFilter::default(), PageStart::Beginning, 100)
            .await
            .unwrap();
        page.items.iter().map(|a| (a.file_name.clone(), a.id)).collect()
    }

    async fn referenced(&self, name: &str, files: &[(&str, &[u8])]) -> StorageRootId {
        let dir = self.data.path().join(name);
        for (rel, bytes) in files {
            put(&dir, rel, bytes);
        }
        let root = self
            .app
            .add_referenced_folder(self.library, dir.to_str().unwrap())
            .await
            .unwrap();
        let job = wait(&self.app, self.app.start_scan(root.id).await.unwrap().id).await;
        assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
        root.id
    }

    async fn managed_s3(&self, prefix: &str) -> StorageRootId {
        self.app
            .add_s3_root(
                self.library,
                S3RootRequest {
                    display_name: None,
                    endpoint: Some(self.server.endpoint()),
                    region: String::new(),
                    bucket: "family".into(),
                    prefix: prefix.into(),
                    path_style: None,
                    access_key_id: ACCESS_KEY.into(),
                    secret_access_key: Secret::new(SECRET_KEY),
                    managed: true,
                },
            )
            .await
            .unwrap()
            .id
    }

    async fn objects(&self, prefix: &str) -> BTreeMap<String, Vec<u8>> {
        let client = self.server.client();
        let listed = client
            .list_objects_v2()
            .bucket("family")
            .prefix(prefix)
            .send()
            .await
            .unwrap();
        let mut out = BTreeMap::new();
        for key in listed.contents().iter().filter_map(|o| o.key()) {
            if key.contains("/.imgstow/") {
                continue;
            }
            let got = client.get_object().bucket("family").key(key).send().await.unwrap();
            out.insert(key.to_owned(), got.body.collect().await.unwrap().into_bytes().to_vec());
        }
        out
    }

    async fn run(&self, request: TransferRequest) -> imgstow_application::transfer::Transfer {
        let planned = self.app.create_transfer(self.library, request).await.unwrap();
        if planned.status == TransferStatus::Finished {
            return planned;
        }
        let started = self.app.start_transfer(planned.id).await.unwrap();
        let job = wait(&self.app, started.copy_job_id.unwrap()).await;
        assert!(
            matches!(job.status, JobStatus::Succeeded | JobStatus::CompletedWithErrors),
            "{job:?}"
        );
        self.app.get_transfer(planned.id).await.unwrap()
    }
}

#[tokio::test]
async fn copies_to_s3_keep_the_asset_and_its_sidecar() {
    let e = env().await;
    let photos = e
        .referenced(
            "photos",
            &[
                ("2024/a.jpg", b"photo a"),
                ("2024/a.jpg.xmp", b"<x:xmpmeta>darktable history</x:xmpmeta>"),
                ("2024/b.jpg", b"photo b"),
                ("2023/c.jpg", b"photo c"),
            ],
        )
        .await;
    let before = snapshot(&e.data.path().join("photos"));
    let cloud = e.managed_s3("library").await;
    let ids = e.ids().await;

    let transfer = e
        .run(TransferRequest {
            assets: vec![ids["a.jpg"], ids["b.jpg"]],
            from_root: None,
            target: cloud,
            mode: TransferMode::Copy,
        })
        .await;
    assert_eq!(transfer.status, TransferStatus::Finished);
    let s = &transfer.summary;
    assert_eq!((s.media, s.bytes, s.committed, s.failed), (2, 14, 2, 0), "{s:?}");

    let objects = e.objects("library/").await;
    assert_eq!(
        objects.get("library/2024/a.jpg").map(Vec::as_slice),
        Some(&b"photo a"[..])
    );
    assert_eq!(
        objects.get("library/2024/b.jpg").map(Vec::as_slice),
        Some(&b"photo b"[..])
    );
    assert_eq!(
        objects.get("library/2024/a.jpg.xmp").map(Vec::as_slice),
        Some(&b"<x:xmpmeta>darktable history</x:xmpmeta>"[..]),
        "the sidecar travels along"
    );
    assert_eq!(
        snapshot(&e.data.path().join("photos")),
        before,
        "a copy only reads the source"
    );

    // Same asset, two locations; the copy is verified.
    let a = e.app.get_asset(ids["a.jpg"]).await.unwrap();
    assert_eq!(a.locations.len(), 2);
    let copy = a.locations.iter().find(|l| l.storage_root_id == cloud).unwrap();
    assert_eq!(copy.relative_path, "2024/a.jpg");
    assert_eq!(copy.sidecar_path.as_deref(), Some("2024/a.jpg.xmp"));
    assert_eq!(e.ids().await.len(), 3, "no new media");

    // Planning again: what is on the target already is not copied twice.
    let again = e
        .app
        .create_transfer(
            e.library,
            TransferRequest {
                assets: vec![],
                from_root: Some(photos),
                target: cloud,
                mode: TransferMode::Copy,
            },
        )
        .await
        .unwrap();
    assert_eq!((again.summary.media, again.summary.already_there), (1, 2));

    // Reads prefer the local copy, and use the bucket while the folder is offline.
    let (root, _, _, _) = e.catalog.readable_location(ids["a.jpg"]).await.unwrap().unwrap();
    assert_eq!(root.id, photos);
    e.catalog
        .set_root_availability(photos, Availability::Offline)
        .await
        .unwrap();
    let (root, _, _, _) = e.catalog.readable_location(ids["a.jpg"]).await.unwrap().unwrap();
    assert_eq!(root.id, cloud);
    let (root, path, _, _) = e.catalog.readable_location(ids["a.jpg"]).await.unwrap().unwrap();
    let local = e.storage.local_file(&root, &path).await.unwrap();
    assert_eq!(std::fs::read(local).unwrap(), b"photo a");

    // From the bucket into a managed folder (the folder copy is offline, so
    // the bucket is the source): downloaded, checked, placed.
    let managed_dir = e.data.path().join("managed");
    let managed = e
        .app
        .add_managed_folder(e.library, managed_dir.to_str().unwrap())
        .await
        .unwrap()
        .id;
    let back = e
        .run(TransferRequest {
            assets: vec![ids["a.jpg"]],
            from_root: None,
            target: managed,
            mode: TransferMode::Copy,
        })
        .await;
    assert_eq!(
        (back.summary.committed, back.summary.failed),
        (1, 0),
        "{:?}",
        back.summary
    );
    assert_eq!(std::fs::read(managed_dir.join("2024/a.jpg")).unwrap(), b"photo a");
    assert_eq!(e.app.get_asset(ids["a.jpg"]).await.unwrap().locations.len(), 3);

    // Wrong requests.
    let refused = e
        .app
        .create_transfer(
            e.library,
            TransferRequest {
                assets: vec![ids["a.jpg"]],
                from_root: None,
                target: photos,
                mode: TransferMode::Copy,
            },
        )
        .await;
    assert!(matches!(refused, Err(AppError::InvalidInput(_))), "{refused:?}");
    let refused = e
        .app
        .create_transfer(
            e.library,
            TransferRequest {
                assets: vec![],
                from_root: None,
                target: cloud,
                mode: TransferMode::Copy,
            },
        )
        .await;
    assert!(matches!(refused, Err(AppError::InvalidInput(_))), "{refused:?}");
}

#[tokio::test]
async fn moves_delete_only_managed_sources_that_still_match() {
    let e = env().await;
    // A managed folder filled by an import, and a referenced folder.
    let managed_dir = e.data.path().join("managed");
    let managed = e
        .app
        .add_managed_folder(e.library, managed_dir.to_str().unwrap())
        .await
        .unwrap()
        .id;
    let card = e.data.path().join("card");
    put(&card, "DCIM/m1.jpg", b"managed one");
    put(&card, "DCIM/m2.jpg", b"managed two");
    let import = e
        .app
        .create_import(e.library, card.to_str().unwrap(), managed, ImportLayout::Flat)
        .await
        .unwrap();
    wait(&e.app, import.plan_job_id.unwrap()).await;
    let started = e.app.start_import(import.id).await.unwrap();
    wait(&e.app, started.copy_job_id.unwrap()).await;
    e.referenced("referenced", &[("r.jpg", b"referenced")]).await;
    let referenced_before = snapshot(&e.data.path().join("referenced"));
    let cloud = e.managed_s3("moved").await;
    let ids = e.ids().await;
    let m1_path = managed_dir.join(
        e.app.get_asset(ids["m1.jpg"]).await.unwrap().locations[0]
            .relative_path
            .clone(),
    );
    let m2_path = managed_dir.join(
        e.app.get_asset(ids["m2.jpg"]).await.unwrap().locations[0]
            .relative_path
            .clone(),
    );

    // m2 changes after it was cataloged: the copy is checked against the
    // cataloged SHA-256 and fails; nothing is deleted.
    std::fs::write(&m2_path, b"edited by another program").unwrap();
    let transfer = e
        .run(TransferRequest {
            assets: vec![ids["m1.jpg"], ids["m2.jpg"], ids["r.jpg"]],
            from_root: None,
            target: cloud,
            mode: TransferMode::Move,
        })
        .await;
    let s = &transfer.summary;
    assert_eq!(
        (s.media, s.committed, s.cleaned, s.kept, s.failed),
        (3, 2, 1, 1, 1),
        "{s:?}"
    );

    // m1: moved. The asset keeps its ID; its only location is in the bucket.
    assert!(!m1_path.exists(), "the managed source is deleted");
    let m1 = e.app.get_asset(ids["m1.jpg"]).await.unwrap();
    assert_eq!(m1.locations.len(), 1);
    assert_eq!(m1.locations[0].storage_root_id, cloud);
    // m2: changed, so the copy failed and the source is untouched.
    assert_eq!(std::fs::read(&m2_path).unwrap(), b"edited by another program");
    assert_eq!(e.app.get_asset(ids["m2.jpg"]).await.unwrap().locations.len(), 1);
    // r: referenced, so it was copied and kept.
    assert_eq!(snapshot(&e.data.path().join("referenced")), referenced_before);
    assert_eq!(e.app.get_asset(ids["r.jpg"]).await.unwrap().locations.len(), 2);
    let objects = e.objects("moved/").await;
    assert_eq!(objects.len(), 2, "{:?}", objects.keys().collect::<Vec<_>>());
    assert_eq!(e.ids().await.len(), 3);
}

#[tokio::test]
async fn an_interrupted_transfer_continues_without_duplicates() {
    let e = env().await;
    e.referenced(
        "photos",
        &[("a.jpg", b"photo a"), ("b.jpg", b"photo b"), ("c.jpg", b"photo c")],
    )
    .await;
    let cloud = e.managed_s3("library").await;
    let ids = e.ids().await;
    let planned = e
        .app
        .create_transfer(
            e.library,
            TransferRequest {
                assets: ids.values().copied().collect(),
                from_root: None,
                target: cloud,
                mode: TransferMode::Copy,
            },
        )
        .await
        .unwrap();
    assert_eq!(planned.summary.media, 3);

    // A crash during the copy, after one file was published but before it
    // was in the catalog, and while another one waited in staging.
    let items = e.catalog.pending_transfer_items(planned.id, None, 10).await.unwrap();
    let target = e.catalog.get_storage_root(cloud).await.unwrap().unwrap();
    for (item, state) in items
        .iter()
        .zip([TransferItemState::Published, TransferItemState::Staged])
    {
        let source = e.catalog.get_storage_root(item.source_root_id).await.unwrap().unwrap();
        let staging = item.id.to_string();
        e.storage
            .stage_copy(&source, &item.source_path, &target, &staging)
            .await
            .unwrap();
        if state == TransferItemState::Published {
            e.storage
                .publish_staged(&target, &staging, &item.target_path)
                .await
                .unwrap();
        }
        e.catalog
            .set_transfer_item_state(planned.id, item.seq, state, None)
            .await
            .unwrap();
    }
    e.catalog
        .set_transfer_status(planned.id, TransferStatus::Copying, None, None)
        .await
        .unwrap();

    assert_eq!(e.app.recover_transfers().await.unwrap(), 1);
    let recovered = e.app.get_transfer(planned.id).await.unwrap();
    assert_eq!(recovered.status, TransferStatus::Planned);
    assert!(recovered.message.unwrap().contains("interrupted"));

    let started = e.app.start_transfer(planned.id).await.unwrap();
    let job = wait(&e.app, started.copy_job_id.unwrap()).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    let done = e.app.get_transfer(planned.id).await.unwrap();
    assert_eq!((done.summary.committed, done.summary.failed), (3, 0));
    let objects = e.objects("library/").await;
    assert_eq!(
        objects.keys().cloned().collect::<Vec<_>>(),
        ["library/a.jpg", "library/b.jpg", "library/c.jpg"]
    );
    for id in ids.values() {
        assert_eq!(e.app.get_asset(*id).await.unwrap().locations.len(), 2);
    }
    // Finished: it can neither start nor be discarded again.
    assert!(matches!(
        e.app.start_transfer(planned.id).await,
        Err(AppError::Conflict(_))
    ));
    assert!(matches!(
        e.app.discard_transfer(planned.id).await,
        Err(AppError::Conflict(_))
    ));
}
