//! Offline copies (STO-03, ADR 0050): pinned media and albums are copied into
//! the offline store, checked against their SHA-256, and read from there
//! while their storage is unreachable; media on the store's own disk need no
//! copy; unpinned copies go; the timeline filters by storage; requests and
//! bytes are measured per bucket.

use imgstow_application::model::{AlbumKind, PageStart, StorageFilter, TimelineFilter};
use imgstow_application::offline::{OfflinePinRequest, OfflineStatus};
use imgstow_application::ports::CatalogRepository;
use imgstow_application::s3::{S3RootRequest, Secret};
use imgstow_application::storage_router::StorageRouter;
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{AssetId, Availability, JobStatus, LibraryId, StorageRootId};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use imgstow_storage_s3::testing::{ACCESS_KEY, SECRET_KEY, TestServer};
use imgstow_storage_s3::{S3Options, S3Storage};
use std::collections::BTreeMap;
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

/// Files in the offline store (not its work area).
fn stored_files(data: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for shard in std::fs::read_dir(data.join("offline")).into_iter().flatten().flatten() {
        if shard.file_name() == ".imgstow" {
            continue;
        }
        for entry in std::fs::read_dir(shard.path()).into_iter().flatten().flatten() {
            out.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

/// Waits until the latest sync is over and `done` holds.
async fn settle(app: &App, library: LibraryId, done: impl Fn(&OfflineStatus) -> bool) -> OfflineStatus {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let status = app.offline_status(library).await.unwrap();
        let idle = status.last_sync.as_ref().is_some_and(|j| j.status.is_terminal());
        if idle && done(&status) {
            return status;
        }
        if Instant::now() >= deadline {
            let issues = match &status.last_sync {
                Some(job) => app.job_issues(job.id, 20).await.unwrap(),
                None => Vec::new(),
            };
            panic!("offline sync did not settle: {status:?}\n{issues:?}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn ids(app: &App, library: LibraryId, filter: TimelineFilter) -> BTreeMap<String, AssetId> {
    let page = app
        .list_assets(library, filter, PageStart::Beginning, 100)
        .await
        .unwrap();
    page.items.iter().map(|a| (a.file_name.clone(), a.id)).collect()
}

fn on(storage: StorageFilter) -> TimelineFilter {
    TimelineFilter {
        storage: Some(storage),
        ..TimelineFilter::default()
    }
}

#[tokio::test]
async fn pinned_media_stay_readable_without_their_bucket() {
    if !tools_present() {
        return;
    }
    let server = TestServer::start().await;
    server.create_bucket("family").await;
    for (key, name) in [
        ("2024/a.jpg", "exif-full-rot6.jpg"),
        ("2024/b.jpg", "exif-south-west.jpg"),
        ("2024/c.jpg", "similar-base.jpg"),
    ] {
        server.put("family", key, &fixture(name)).await;
    }
    let data = tempfile::tempdir().unwrap();
    let catalog = Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap());
    let s3 = Arc::new(S3Storage::new(S3Options::new(
        data.path().join("secrets"),
        data.path().join("cache/originals"),
    )));
    let app = App::new(
        catalog.clone(),
        Arc::new(StorageRouter::new(Arc::new(FilesystemStorage::new())).with_s3(s3)),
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
    let bucket = app
        .add_s3_root(
            library,
            S3RootRequest {
                display_name: None,
                endpoint: Some(server.endpoint()),
                region: String::new(),
                bucket: "family".into(),
                prefix: "2024".into(),
                path_style: None,
                access_key_id: ACCESS_KEY.into(),
                secret_access_key: Secret::new(SECRET_KEY),
                managed: false,
            },
        )
        .await
        .unwrap()
        .id;
    // A local folder on the same disk as the offline store.
    let local_dir = data.path().join("photos");
    std::fs::create_dir_all(&local_dir).unwrap();
    std::fs::write(local_dir.join("local.jpg"), fixture("exif-digitized-only.jpg")).unwrap();
    let local = app
        .add_referenced_folder(library, local_dir.to_str().unwrap())
        .await
        .unwrap()
        .id;
    for root in [bucket, local] {
        let job = app.start_scan(root).await.unwrap().id;
        let deadline = Instant::now() + Duration::from_secs(30);
        while !app.get_job(job).await.unwrap().status.is_terminal() {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(app.get_job(job).await.unwrap().status, JobStatus::Succeeded);
    }
    let all = ids(&app, library, TimelineFilter::default()).await;
    assert_eq!(all.len(), 4);

    // Storage filter.
    assert_eq!(ids(&app, library, on(StorageFilter::Remote)).await.len(), 3);
    assert_eq!(
        ids(&app, library, on(StorageFilter::Local))
            .await
            .keys()
            .collect::<Vec<_>>(),
        ["local.jpg"]
    );
    assert!(ids(&app, library, on(StorageFilter::OfflineCopy)).await.is_empty());

    // Pin a, b through an album, and the local photo.
    let album = app
        .create_album(library, None, AlbumKind::Album, "Travel")
        .await
        .unwrap()
        .id;
    app.change_album_items(album, vec![all["b.jpg"]], vec![]).await.unwrap();
    app.pin_offline(
        library,
        OfflinePinRequest {
            assets: vec![all["a.jpg"], all["local.jpg"]],
            albums: vec![album],
            pinned: true,
        },
    )
    .await
    .unwrap();
    let status = settle(&app, library, |s| s.stored_media == 2).await;
    assert_eq!(status.pinned_media, 3);
    assert_eq!(status.on_this_disk, 1, "the local photo needs no copy: {status:?}");
    assert_eq!((status.waiting_media, status.unreachable_media), (0, 0));
    assert_eq!(status.pinned_albums, vec![album]);
    assert_eq!(status.last_sync.unwrap().status, JobStatus::Succeeded);
    let shas: Vec<String> = {
        let mut v = Vec::new();
        for name in ["a.jpg", "b.jpg"] {
            v.push(
                app.get_asset(all[name]).await.unwrap().locations[0]
                    .content_sha256
                    .clone(),
            );
        }
        v.sort();
        v
    };
    assert_eq!(stored_files(data.path()), shas, "stored under their SHA-256");
    let a = app.get_asset(all["a.jpg"]).await.unwrap();
    assert!(a.offline.pinned && a.offline.stored);
    let c = app.get_asset(all["c.jpg"]).await.unwrap();
    assert!(!c.offline.pinned && !c.offline.stored);
    assert_eq!(ids(&app, library, on(StorageFilter::OfflineCopy)).await.len(), 2);

    // Measured, not estimated.
    let usage = app.storage_usage(library).await.unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].root_id, bucket);
    assert!(
        usage[0].usage.requests > 0 && usage[0].usage.bytes_downloaded > 0,
        "{usage:?}"
    );

    // The bucket goes away: pinned media are still readable, the other is not.
    catalog
        .set_root_availability(bucket, Availability::Offline)
        .await
        .unwrap();
    std::fs::remove_dir_all(data.path().join("cache").join(library.to_string())).ok();
    std::fs::remove_dir_all(data.path().join("cache/originals")).ok();
    for name in ["a.jpg", "b.jpg"] {
        let thumb = app.thumbnail(all[name], true).await;
        assert!(thumb.is_ok(), "{name}: {thumb:?}");
    }
    assert!(app.thumbnail(all["c.jpg"], true).await.is_err());
    let unreachable = ids(&app, library, on(StorageFilter::Unreachable)).await;
    assert_eq!(unreachable.keys().collect::<Vec<_>>(), ["c.jpg"]);
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 100)
        .await
        .unwrap();
    for item in &page.items {
        assert_eq!(item.available, item.file_name != "c.jpg", "{}", item.file_name);
    }

    // Media added to a pinned album later are pinned too; while the bucket
    // is unreachable they wait.
    app.change_album_items(album, vec![all["c.jpg"]], vec![]).await.unwrap();
    let status = settle(&app, library, |s| s.last_sync.as_ref().is_some_and(|j| j.missing == 1)).await;
    assert_eq!((status.waiting_media, status.unreachable_media), (1, 1));
    catalog
        .set_root_availability(bucket, Availability::Online)
        .await
        .unwrap();
    app.start_offline_sync(library).await.unwrap();
    settle(&app, library, |s| s.stored_media == 3).await;

    // Unpinning: the copies go at the next sync, the originals stay.
    app.pin_offline(
        library,
        OfflinePinRequest {
            assets: vec![all["a.jpg"], all["local.jpg"]],
            albums: vec![album],
            pinned: false,
        },
    )
    .await
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !stored_files(data.path()).is_empty() {
        assert!(Instant::now() < deadline, "copies were not removed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(catalog.offline_copies().await.unwrap().is_empty());
    assert_eq!(app.offline_status(library).await.unwrap().pinned_media, 0);
    assert_eq!(ids(&app, library, TimelineFilter::default()).await.len(), 4);
    assert!(local_dir.join("local.jpg").exists());
    let _: StorageRootId = local;
}
