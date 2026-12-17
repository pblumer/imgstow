//! Integration tests of the SQLite catalog against a real database file.

use imgstow_application::AppError;
use imgstow_application::model::*;
use imgstow_application::ports::CatalogRepository;
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{
    AccessMode, AssetId, Availability, CaptureTime, CaptureTimeSource, JobId, JobStatus, LibraryId, LocationId,
    MediaFormat, Presence, RelativeMediaPath, StorageRootId,
};
use std::collections::HashSet;
use time::OffsetDateTime;

struct Fixture {
    _dir: tempfile::TempDir,
    catalog: SqliteCatalog,
    library: LibraryId,
    root: StorageRoot,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let catalog = SqliteCatalog::open(dir.path()).await.unwrap();
    let library = Library {
        id: LibraryId::new(),
        name: "Family".into(),
        created_at: OffsetDateTime::now_utc(),
    };
    catalog.create_library(&library).await.unwrap();
    let root = StorageRoot {
        id: StorageRootId::new(),
        library_id: library.id,
        provider: ProviderKind::Filesystem,
        location: "/photos".into(),
        display_name: "photos".into(),
        access_mode: AccessMode::ReadOnly,
        availability: Availability::Online,
        created_at: OffsetDateTime::now_utc(),
        last_scan_at: None,
    };
    catalog.insert_storage_root(&root).await.unwrap();
    Fixture {
        _dir: dir,
        catalog,
        library: library.id,
        root,
    }
}

fn sha(n: u32) -> String {
    format!("{n:064x}")
}

fn mtime(secs: i64) -> Option<OffsetDateTime> {
    Some(OffsetDateTime::from_unix_timestamp(secs).unwrap() + time::Duration::nanoseconds(123_456_789))
}

async fn scan_job(f: &Fixture) -> JobId {
    let job = Job {
        id: JobId::new(),
        kind: JobKind::Scan,
        library_id: f.library,
        storage_root_id: Some(f.root.id),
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
        created_at: OffsetDateTime::now_utc(),
        finished_at: None,
    };
    f.catalog.create_job(&job).await.unwrap();
    job.id
}

/// Inserts an asset captured at `exif` ("YYYY:MM:DD HH:MM:SS") at `path`.
async fn add(f: &Fixture, job: JobId, path: &str, exif: &str, n: u32) -> (AssetId, LocationId) {
    let metadata = ExtractedMetadata {
        width: Some(4000),
        height: Some(3000),
        orientation: Some(6),
        camera_make: Some("Maker".into()),
        gps: Some((47.37, 8.54)),
        ..ExtractedMetadata::default()
    };
    let capture = CaptureTime::from_exif(exif, Some("+01:00"), CaptureTimeSource::ExifOriginal).unwrap();
    let asset = NewAsset {
        id: AssetId::new(),
        library_id: f.library,
        kind: MediaFormat::Jpeg.kind(),
        format: MediaFormat::Jpeg,
        metadata,
        capture_time: capture,
    };
    let location = NewLocation {
        id: LocationId::new(),
        asset_id: asset.id,
        storage_root_id: f.root.id,
        relative_path: RelativeMediaPath::new(path).unwrap(),
        size_bytes: 1000 + u64::from(n),
        modified_at: mtime(1_700_000_000 + i64::from(n)),
        content_sha256: sha(n),
        metadata_version: 1,
    };
    f.catalog
        .insert_asset_with_location(&asset, &location, job)
        .await
        .unwrap();
    (asset.id, location.id)
}

#[tokio::test]
async fn reopening_applies_migrations_once_and_db_is_consistent() {
    let dir = tempfile::tempdir().unwrap();
    let first = SqliteCatalog::open(dir.path()).await.unwrap();
    first.close().await;
    let second = SqliteCatalog::open(dir.path()).await.unwrap();
    assert!(second.integrity_check().await.unwrap().is_empty());
    assert!(second.list_libraries().await.unwrap().is_empty());
}

#[tokio::test]
async fn timeline_pages_are_complete_ordered_and_stable() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    // 25 assets; five share the same capture time to exercise the id tie-breaker.
    for n in 0..25u32 {
        let day = if n < 5 { 1 } else { n };
        add(
            &f,
            job,
            &format!("2023/img_{n:02}.jpg"),
            &format!("2023:01:{:02} 10:00:00", day.min(28)),
            n,
        )
        .await;
    }

    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let page = f
            .catalog
            .list_assets(f.library, None, cursor.as_deref(), 10)
            .await
            .unwrap();
        assert_eq!(page.total, 25);
        seen.extend(page.items.iter().map(|a| (a.capture_local.clone(), a.id)));
        pages += 1;
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    assert_eq!(seen.len(), 25);
    assert_eq!(
        seen.iter().map(|(_, id)| *id).collect::<HashSet<_>>().len(),
        25,
        "no duplicates"
    );
    let mut sorted = seen.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(seen, sorted, "newest first, id descending within equal times");

    let first = f
        .catalog
        .list_assets(f.library, None, None, 1)
        .await
        .unwrap()
        .items
        .remove(0);
    assert_eq!(first.file_name, "img_24.jpg");
    assert_eq!(
        (first.width, first.height),
        (Some(3000), Some(4000)),
        "orientation 6 swaps display axes"
    );
    assert_eq!(first.capture_offset.as_deref(), Some("+01:00"));
    assert!(first.available);

    let err = f
        .catalog
        .list_assets(f.library, None, Some("not a cursor"), 10)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
}

#[tokio::test]
async fn unseen_locations_become_missing_and_are_never_deleted() {
    let f = fixture().await;
    let job1 = scan_job(&f).await;
    let (kept, kept_loc) = add(&f, job1, "a.jpg", "2023:01:01 10:00:00", 1).await;
    let (gone, _) = add(&f, job1, "b.jpg", "2023:01:02 10:00:00", 2).await;
    f.catalog
        .finish_job(job1, JobStatus::Succeeded, &JobProgress::default(), None)
        .await
        .unwrap();

    let job2 = scan_job(&f).await;
    f.catalog
        .mark_location_seen(kept_loc, job2, 1001, mtime(1_700_000_001))
        .await
        .unwrap();
    assert_eq!(f.catalog.mark_unseen_missing(f.root.id, job2).await.unwrap(), 1);
    // Idempotent: a second pass finds nothing new.
    assert_eq!(f.catalog.mark_unseen_missing(f.root.id, job2).await.unwrap(), 0);

    let detail = f
        .catalog
        .get_asset(gone)
        .await
        .unwrap()
        .expect("missing asset stays cataloged");
    assert_eq!(detail.locations[0].presence, Presence::Missing);
    assert!(!detail.summary.available);
    assert!(f.catalog.readable_location(gone).await.unwrap().is_none());

    let (root, path, sha256, format) = f.catalog.readable_location(kept).await.unwrap().unwrap();
    assert_eq!(
        (root.id, path.as_str(), sha256.as_str(), format),
        (f.root.id, "a.jpg", sha(1).as_str(), MediaFormat::Jpeg)
    );

    // A file that reappears is present again.
    let missing_loc = detail.locations[0].id;
    f.catalog
        .mark_location_seen(missing_loc, job2, 1002, mtime(1_700_000_002))
        .await
        .unwrap();
    assert!(f.catalog.get_asset(gone).await.unwrap().unwrap().summary.available);

    // Offline roots make assets unavailable without changing their presence.
    f.catalog
        .set_root_availability(f.root.id, Availability::Offline)
        .await
        .unwrap();
    let detail = f.catalog.get_asset(kept).await.unwrap().unwrap();
    assert!(!detail.summary.available);
    assert_eq!(detail.locations[0].presence, Presence::Present);
    assert_eq!(detail.locations[0].root_availability, Availability::Offline);
    assert!(f.catalog.readable_location(kept).await.unwrap().is_none());
}

#[tokio::test]
async fn known_locations_roundtrip_exact_mtime_and_detect_collisions() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (asset, location) = add(&f, job, "Trip/Café.JPG", "2023:01:01 10:00:00", 7).await;

    let known = f
        .catalog
        .find_location(f.root.id, &RelativeMediaPath::new("Trip/Café.JPG").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((known.id, known.asset_id), (location, asset));
    assert_eq!(known.modified_at, mtime(1_700_000_007), "nanoseconds survive");
    assert_eq!(known.size_bytes, 1007);

    // Same name in decomposed Unicode form and different case.
    let other = RelativeMediaPath::new("trip/cafe\u{301}.jpg").unwrap();
    assert!(f.catalog.find_location(f.root.id, &other).await.unwrap().is_none());
    assert_eq!(
        f.catalog
            .find_colliding_path(f.root.id, &other)
            .await
            .unwrap()
            .as_deref(),
        Some("Trip/Café.JPG")
    );
    let same = RelativeMediaPath::new("Trip/Café.JPG").unwrap();
    assert!(f.catalog.find_colliding_path(f.root.id, &same).await.unwrap().is_none());
}

#[tokio::test]
async fn external_change_keeps_identity_and_replaces_metadata() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (asset, location) = add(&f, job, "x.jpg", "2023:01:01 10:00:00", 1).await;
    let capture = CaptureTime::from_exif("2024:05:05 12:00:00", None, CaptureTimeSource::ExifDigitized).unwrap();
    let metadata = ExtractedMetadata {
        width: Some(10),
        height: Some(20),
        ..ExtractedMetadata::default()
    };
    f.catalog
        .update_location_content(
            location,
            asset,
            MediaFormat::Jpeg,
            &metadata,
            &capture,
            55,
            mtime(5),
            &sha(99),
            job,
            1,
        )
        .await
        .unwrap();
    let detail = f.catalog.get_asset(asset).await.unwrap().unwrap();
    assert_eq!(detail.summary.id, asset);
    assert_eq!(detail.locations[0].content_sha256, sha(99));
    assert_eq!(detail.summary.capture_local, "2024-05-05T12:00:00");
    assert_eq!(detail.summary.capture_offset, None);
    assert_eq!((detail.summary.width, detail.orientation), (Some(10), None));
    assert_eq!(detail.camera_make, None, "stale metadata is replaced, not merged");

    let wrong = f
        .catalog
        .update_location_content(
            location,
            AssetId::new(),
            MediaFormat::Jpeg,
            &metadata,
            &capture,
            1,
            None,
            &sha(1),
            job,
            1,
        )
        .await;
    assert!(matches!(wrong, Err(AppError::NotFound(_))));
}

#[tokio::test]
async fn job_lifecycle_counts_issues_and_recovers_stale_jobs() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    assert_eq!(f.catalog.active_job_for_root(f.root.id).await.unwrap(), Some(job));

    f.catalog
        .add_job_issue(job, IssueSeverity::Warning, "a.jpg", "no EXIF")
        .await
        .unwrap();
    f.catalog
        .add_job_issue(job, IssueSeverity::Error, "b.jpg", "unreadable")
        .await
        .unwrap();
    let progress = JobProgress {
        discovered: 3,
        processed: 3,
        added: 2,
        error_count: 1,
        ..JobProgress::default()
    };
    f.catalog.update_job_progress(job, &progress).await.unwrap();
    f.catalog
        .finish_job(job, JobStatus::CompletedWithErrors, &progress, Some("done"))
        .await
        .unwrap();

    let stored = f.catalog.get_job(job).await.unwrap().unwrap();
    assert_eq!(stored.status, JobStatus::CompletedWithErrors);
    assert_eq!(
        (stored.added, stored.error_count, stored.warning_count),
        (2, 1, 1),
        "warnings are not lost"
    );
    assert!(stored.finished_at.is_some());
    let issues = f.catalog.list_job_issues(job, 10).await.unwrap();
    assert_eq!(
        issues.iter().map(|i| i.severity).collect::<Vec<_>>(),
        [IssueSeverity::Warning, IssueSeverity::Error]
    );
    assert_eq!(f.catalog.active_job_for_root(f.root.id).await.unwrap(), None);

    // A finished job cannot be finished or progressed again.
    let again = f.catalog.finish_job(job, JobStatus::Succeeded, &progress, None).await;
    assert!(matches!(again, Err(AppError::Conflict(_))));
    assert!(
        f.catalog
            .finish_job(job, JobStatus::Running, &progress, None)
            .await
            .is_err()
    );

    let stale = scan_job(&f).await;
    assert_eq!(f.catalog.mark_stale_jobs_interrupted().await.unwrap(), 1);
    let stale = f.catalog.get_job(stale).await.unwrap().unwrap();
    assert_eq!(stale.status, JobStatus::Interrupted);
    assert_eq!(f.catalog.list_jobs(f.library, 10).await.unwrap().len(), 2);
}

#[tokio::test]
async fn derivatives_upsert_and_constraints_hold() {
    let f = fixture().await;
    let failed = DerivativeRecord {
        status: DerivativeStatus::Failed,
        generator: "vips 8.19".into(),
        error: Some("boom".into()),
    };
    f.catalog
        .put_derivative(f.library, &sha(1), "thumb-512", &failed)
        .await
        .unwrap();
    let ready = DerivativeRecord {
        status: DerivativeStatus::Ready,
        generator: "vips 8.19".into(),
        error: None,
    };
    f.catalog
        .put_derivative(f.library, &sha(1), "thumb-512", &ready)
        .await
        .unwrap();
    let got = f
        .catalog
        .get_derivative(f.library, &sha(1), "thumb-512")
        .await
        .unwrap()
        .unwrap();
    assert_eq!((got.status, got.error), (DerivativeStatus::Ready, None));
    assert!(
        f.catalog
            .get_derivative(f.library, &sha(1), "preview-2048")
            .await
            .unwrap()
            .is_none()
    );

    // The same folder cannot be added twice to a library.
    let duplicate = StorageRoot {
        id: StorageRootId::new(),
        ..f.root.clone()
    };
    assert!(matches!(
        f.catalog.insert_storage_root(&duplicate).await,
        Err(AppError::Conflict(_))
    ));

    f.catalog
        .append_audit("test", "subject", serde_json::json!({ "k": 1 }))
        .await
        .unwrap();
}

#[tokio::test]
async fn backup_is_a_consistent_openable_copy() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    for n in 0..3 {
        add(&f, job, &format!("{n}.jpg"), "2023:01:01 10:00:00", n).await;
    }
    let target_dir = tempfile::tempdir().unwrap();
    let target = target_dir.path().join(imgstow_catalog::CATALOG_FILE);
    f.catalog.backup_to(&target).await.unwrap();
    assert!(matches!(f.catalog.backup_to(&target).await, Err(AppError::Conflict(_))));

    let restored = SqliteCatalog::open(target_dir.path()).await.unwrap();
    assert!(restored.integrity_check().await.unwrap().is_empty());
    assert_eq!(restored.list_assets(f.library, None, None, 10).await.unwrap().total, 3);
}

#[tokio::test]
async fn timeline_can_be_restricted_to_a_folder() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (top, _) = add(&f, job, "top.jpg", "2024:01:01 10:00:00", 1).await;
    let (noel, _) = add(&f, job, "Noel/a.jpg", "2024:01:02 10:00:00", 2).await;
    let (deep, _) = add(&f, job, "Noel/2024/b.jpg", "2024:01:03 10:00:00", 3).await;
    let (underscore, _) = add(&f, job, "a_b/sub/x.jpg", "2024:01:04 10:00:00", 4).await;
    let (_lookalike, _) = add(&f, job, "axb/sub/y.jpg", "2024:01:05 10:00:00", 5).await;

    let ids = |page: AssetPage| page.items.into_iter().map(|a| a.id).collect::<Vec<_>>();
    let folder = |path: &str, recursive: bool| FolderFilter {
        root: f.root.id,
        path: path.into(),
        recursive,
    };
    let list = |filter: FolderFilter| {
        let catalog = &f.catalog;
        let library = f.library;
        async move { catalog.list_assets(library, Some(&filter), None, 50).await.unwrap() }
    };

    let page = list(folder("", false)).await;
    assert_eq!((ids(page.clone()), page.total), (vec![top], 1));
    assert_eq!(ids(list(folder("Noel", false)).await), vec![noel]);
    assert_eq!(ids(list(folder("Noel", true)).await), vec![deep, noel]);
    assert_eq!(list(folder("", true)).await.total, 5);
    // `_` is literal, not a LIKE wildcard.
    assert_eq!(ids(list(folder("a_b", true)).await), vec![underscore]);
    assert_eq!(list(folder("Nowhere", true)).await.total, 0);

    // Keyset paging works within a folder.
    let first = f
        .catalog
        .list_assets(f.library, Some(&folder("", true)), None, 2)
        .await
        .unwrap();
    let second = f
        .catalog
        .list_assets(f.library, Some(&folder("", true)), first.next_cursor.as_deref(), 10)
        .await
        .unwrap();
    assert_eq!(first.items.len() + second.items.len(), 5);
    assert!(second.next_cursor.is_none());

    let mut counts = f.catalog.folder_counts(f.root.id).await.unwrap();
    counts.sort_by(|a, b| a.path.cmp(&b.path));
    let counts: Vec<(&str, u64)> = counts.iter().map(|c| (c.path.as_str(), c.count)).collect();
    assert_eq!(
        counts,
        vec![("", 1), ("Noel", 1), ("Noel/2024", 1), ("a_b/sub", 1), ("axb/sub", 1)]
    );
}

#[tokio::test]
async fn folder_views_only_count_present_files() {
    let f = fixture().await;
    let first = scan_job(&f).await;
    let (_gone, _) = add(&f, first, "old/a.jpg", "2024:01:01 10:00:00", 1).await;
    let second = scan_job(&f).await;
    let (_kept, kept_location) = add(&f, second, "new/a.jpg", "2024:01:02 10:00:00", 2).await;
    f.catalog
        .mark_location_seen(kept_location, second, 1002, mtime(1_700_000_002))
        .await
        .unwrap();
    assert_eq!(f.catalog.mark_unseen_missing(f.root.id, second).await.unwrap(), 1);

    let counts = f.catalog.folder_counts(f.root.id).await.unwrap();
    assert_eq!(
        counts,
        vec![FolderCount {
            path: "new".into(),
            count: 1
        }]
    );
    let filter = FolderFilter {
        root: f.root.id,
        path: "old".into(),
        recursive: false,
    };
    assert_eq!(
        f.catalog
            .list_assets(f.library, Some(&filter), None, 10)
            .await
            .unwrap()
            .total,
        0
    );
    // The whole-library timeline still lists the missing file (as unavailable).
    assert_eq!(f.catalog.list_assets(f.library, None, None, 10).await.unwrap().total, 2);
}

#[tokio::test]
async fn a_data_directory_is_used_by_one_catalog_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let first = SqliteCatalog::open(dir.path()).await.unwrap();
    let second = SqliteCatalog::open(dir.path()).await;
    assert!(
        matches!(&second, Err(AppError::Conflict(m)) if m.contains("another imgstow process")),
        "{second:?}"
    );
    // A clone shares the lock; closing releases it.
    let clone = first.clone();
    clone.close().await;
    let reopened = SqliteCatalog::open(dir.path()).await.unwrap();
    assert!(reopened.integrity_check().await.unwrap().is_empty());
    drop(first);
}
