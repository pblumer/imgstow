//! Integration tests of the SQLite catalog against a real database file.

use imgstow_application::AppError;
use imgstow_application::model::*;
use imgstow_application::ports::CatalogRepository;
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{
    AccessMode, AlbumName, AssetId, Availability, CaptureTime, CaptureTimeSource, Flag, JobId, JobStatus, LibraryId,
    LocationId, MediaFormat, Presence, RelativeMediaPath, SearchTerms, StorageRootId, TagPath,
};
use std::collections::HashSet;
use time::OffsetDateTime;

struct Fixture {
    _dir: tempfile::TempDir,
    catalog: SqliteCatalog,
    library: LibraryId,
    root: StorageRoot,
}

fn all() -> TimelineFilter {
    TimelineFilter::default()
}

fn in_folder(folder: FolderFilter) -> TimelineFilter {
    TimelineFilter {
        folder: Some(folder),
        ..TimelineFilter::default()
    }
}

fn start(cursor: Option<&str>) -> PageStart {
    cursor.map_or(PageStart::Beginning, |c| PageStart::Cursor(c.to_owned()))
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let catalog = SqliteCatalog::open(dir.path()).await.unwrap();
    let library = Library {
        id: LibraryId::new(),
        name: "Family".into(),
        trash_retention_days: 30,
        created_at: OffsetDateTime::now_utc(),
        role: None,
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
        scan_filter: imgstow_domain::ScanFilter::default(),
        auto_scan_minutes: None,
        connection: None,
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
    add_as(f, job, path, exif, Some("+01:00"), MediaFormat::Jpeg, n).await
}

async fn add_as(
    f: &Fixture,
    job: JobId,
    path: &str,
    exif: &str,
    offset: Option<&str>,
    format: MediaFormat,
    n: u32,
) -> (AssetId, LocationId) {
    let metadata = ExtractedMetadata {
        width: Some(4000),
        height: Some(3000),
        orientation: Some(6),
        camera_make: Some("Maker".into()),
        gps: Some((47.37, 8.54)),
        ..ExtractedMetadata::default()
    };
    let capture = CaptureTime::from_exif(exif, offset, CaptureTimeSource::ExifOriginal).unwrap();
    let asset = NewAsset {
        id: AssetId::new(),
        library_id: f.library,
        kind: format.kind(),
        format,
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
        sidecar: None,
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
            .list_assets(f.library, &all(), &start(cursor.as_deref()), 10)
            .await
            .unwrap();
        assert_eq!(page.total, if pages == 0 { Some(25) } else { None });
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
        .list_assets(f.library, &all(), &PageStart::Beginning, 1)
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
        .list_assets(f.library, &all(), &start(Some("not a cursor")), 10)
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
            None,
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
            None,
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
    assert_eq!(
        restored
            .list_assets(f.library, &all(), &PageStart::Beginning, 10)
            .await
            .unwrap()
            .total,
        Some(3)
    );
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
        async move {
            catalog
                .list_assets(library, &in_folder(filter), &PageStart::Beginning, 50)
                .await
                .unwrap()
        }
    };

    let page = list(folder("", false)).await;
    assert_eq!((ids(page.clone()), page.total), (vec![top], Some(1)));
    assert_eq!(ids(list(folder("Noel", false)).await), vec![noel]);
    assert_eq!(ids(list(folder("Noel", true)).await), vec![deep, noel]);
    assert_eq!(list(folder("", true)).await.total, Some(5));
    // `_` is literal, not a LIKE wildcard.
    assert_eq!(ids(list(folder("a_b", true)).await), vec![underscore]);
    assert_eq!(list(folder("Nowhere", true)).await.total, Some(0));

    // Keyset paging works within a folder.
    let first = f
        .catalog
        .list_assets(f.library, &in_folder(folder("", true)), &PageStart::Beginning, 2)
        .await
        .unwrap();
    let second = f
        .catalog
        .list_assets(
            f.library,
            &in_folder(folder("", true)),
            &start(first.next_cursor.as_deref()),
            10,
        )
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
            .list_assets(f.library, &in_folder(filter), &PageStart::Beginning, 10)
            .await
            .unwrap()
            .total,
        Some(0)
    );
    // The whole-library timeline still lists the missing file (as unavailable).
    assert_eq!(
        f.catalog
            .list_assets(f.library, &all(), &PageStart::Beginning, 10)
            .await
            .unwrap()
            .total,
        Some(2)
    );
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

#[tokio::test]
async fn timeline_groups_by_local_day_with_filters_and_random_access() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    // 23:30 at +01:00 is 22:30 UTC, 00:30 at +09:00 the day before 15:30 UTC:
    // by instant the Tokyo photo would come first; by local time it belongs to
    // the next day. The timeline follows the local day.
    let (late, _) = add_as(
        &f,
        job,
        "a.jpg",
        "2024:03:01 23:30:00",
        Some("+01:00"),
        MediaFormat::Jpeg,
        1,
    )
    .await;
    let (tokyo, _) = add_as(
        &f,
        job,
        "b.jpg",
        "2024:03:02 00:30:00",
        Some("+09:00"),
        MediaFormat::Jpeg,
        2,
    )
    .await;
    let (clip, _) = add_as(&f, job, "c.mp4", "2024:03:02 12:00:00", None, MediaFormat::Mp4, 3).await;
    let mut day3 = Vec::new();
    for n in 0..5 {
        let exif = format!("2024:03:03 10:00:0{n}");
        day3.push(
            add_as(&f, job, &format!("d{n}.jpg"), &exif, None, MediaFormat::Jpeg, 10 + n)
                .await
                .0,
        );
    }

    let days = |filter: TimelineFilter| {
        let catalog = &f.catalog;
        let library = f.library;
        async move {
            catalog
                .timeline_days(library, &filter)
                .await
                .unwrap()
                .into_iter()
                .map(|d| (d.day, d.count))
                .collect::<Vec<_>>()
        }
    };
    let day = |d: &str, n: u64| (d.to_owned(), n);
    assert_eq!(
        days(all()).await,
        vec![day("2024-03-03", 5), day("2024-03-02", 2), day("2024-03-01", 1)]
    );
    let oldest = TimelineFilter {
        order: TimelineOrder::Oldest,
        ..all()
    };
    assert_eq!(
        days(oldest.clone()).await,
        vec![day("2024-03-01", 1), day("2024-03-02", 2), day("2024-03-03", 5)]
    );
    let videos = TimelineFilter {
        kind: Some(KindFilter::Videos),
        ..all()
    };
    assert_eq!(days(videos.clone()).await, vec![day("2024-03-02", 1)]);
    let photos = TimelineFilter {
        kind: Some(KindFilter::Photos),
        ..all()
    };
    assert_eq!(days(photos.clone()).await.iter().map(|d| d.1).sum::<u64>(), 7);

    let page = |filter: TimelineFilter, start: PageStart, limit: u32| {
        let catalog = &f.catalog;
        let library = f.library;
        async move { catalog.list_assets(library, &filter, &start, limit).await.unwrap() }
    };
    let ids = |page: &AssetPage| page.items.iter().map(|a| a.id).collect::<Vec<_>>();

    // Newest first: day 3 (latest second first), then day 2 by local time, then day 1.
    let newest = page(all(), PageStart::Beginning, 50).await;
    let mut expected: Vec<AssetId> = day3.iter().rev().copied().collect();
    expected.extend([clip, tokyo, late]);
    assert_eq!(ids(&newest), expected);
    assert_eq!(newest.total, Some(8));
    let reversed = page(oldest.clone(), PageStart::Beginning, 50).await;
    assert_eq!(ids(&reversed), expected.iter().rev().copied().collect::<Vec<_>>());

    // Random access: day + offset reaches any position with one query.
    let at = |d: &str, offset: u32| PageStart::Day { day: d.into(), offset };
    let jump = page(all(), at("2024-03-03", 3), 3).await;
    assert_eq!(ids(&jump), vec![day3[1], day3[0], clip]);
    assert_eq!(jump.total, None, "counted only on the first page");
    // The cursor continues where the jump ended.
    let next = page(all(), PageStart::Cursor(jump.next_cursor.clone().unwrap()), 10).await;
    assert_eq!(ids(&next), vec![tokyo, late]);
    assert_eq!(
        ids(&page(all(), at("2024-03-02", 0), 10).await),
        vec![clip, tokyo, late]
    );
    assert_eq!(
        ids(&page(oldest.clone(), at("2024-03-02", 1), 2).await),
        vec![clip, day3[0]]
    );
    // A day without media starts at the next day in the order.
    assert_eq!(ids(&page(all(), at("2024-02-29", 0), 10).await), Vec::<AssetId>::new());
    assert_eq!(ids(&page(oldest.clone(), at("2024-02-29", 0), 1).await), vec![late]);
    assert_eq!(ids(&page(videos, PageStart::Beginning, 10).await), vec![clip]);
    assert!(!ids(&page(photos, PageStart::Beginning, 10).await).contains(&clip));

    // A cursor of one order is refused for the other.
    let first = page(all(), PageStart::Beginning, 2).await;
    let err = f
        .catalog
        .list_assets(f.library, &oldest, &start(first.next_cursor.as_deref()), 2)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
}

#[tokio::test]
async fn library_day_counts_follow_inserts_and_changed_capture_days() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (a, a_location) = add(&f, job, "a.jpg", "2024:01:01 10:00:00", 1).await;
    add(&f, job, "b.jpg", "2024:01:01 11:00:00", 2).await;
    add_as(&f, job, "c.mp4", "2024:01:02 10:00:00", None, MediaFormat::Mp4, 3).await;

    // Library days come from the trigger-maintained table; a folder filter
    // that covers everything counts live. Both must always agree.
    let compare = || async {
        let whole = f.catalog.timeline_days(f.library, &all()).await.unwrap();
        let live = f
            .catalog
            .timeline_days(
                f.library,
                &in_folder(FolderFilter {
                    root: f.root.id,
                    path: String::new(),
                    recursive: true,
                }),
            )
            .await
            .unwrap();
        assert_eq!(whole, live);
        whole.into_iter().map(|d| (d.day, d.count)).collect::<Vec<_>>()
    };
    let day = |d: &str, n: u64| (d.to_owned(), n);
    assert_eq!(compare().await, vec![day("2024-01-02", 1), day("2024-01-01", 2)]);

    // Re-read metadata moves `a` to another day through the update trigger.
    let capture = CaptureTime::from_exif("2023:12:31 09:00:00", None, CaptureTimeSource::ExifOriginal).unwrap();
    f.catalog
        .update_location_content(
            a_location,
            a,
            MediaFormat::Jpeg,
            &ExtractedMetadata::default(),
            &capture,
            5,
            None,
            &sha(99),
            job,
            1,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        compare().await,
        vec![day("2024-01-02", 1), day("2024-01-01", 1), day("2023-12-31", 1)]
    );
    let total = f
        .catalog
        .list_assets(f.library, &all(), &PageStart::Beginning, 1)
        .await
        .unwrap()
        .total;
    assert_eq!(total, Some(3));
}

fn tag(path: &str) -> TagPath {
    TagPath::new(path).unwrap()
}

#[tokio::test]
async fn batch_changes_use_revisions_and_maintain_tags() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (a, _) = add(&f, job, "a.jpg", "2024:01:01 10:00:00", 1).await;
    let (b, _) = add(&f, job, "b.jpg", "2024:01:02 10:00:00", 2).await;
    let (c, _) = add(&f, job, "c.jpg", "2024:01:03 10:00:00", 3).await;
    let summary = |id: AssetId| {
        let catalog = &f.catalog;
        async move { catalog.get_asset(id).await.unwrap().unwrap() }
    };
    let rev = |d: &AssetDetail| AssetVersion {
        id: d.summary.id,
        revision: d.summary.revision,
    };
    let (da, db) = (summary(a).await, summary(b).await);
    assert_eq!(
        (da.summary.rating, da.summary.favorite, da.summary.flag),
        (0, false, Flag::None)
    );

    let changes = AssetChanges {
        rating: Some(4),
        favorite: Some(true),
        add_tags: vec![tag("Reisen/Italien/Rom"), tag("Familie")],
        ..AssetChanges::default()
    };
    let unknown = AssetVersion {
        id: AssetId::new(),
        revision: 1,
    };
    let result = f
        .catalog
        .update_assets(f.library, &[rev(&da), rev(&db), unknown], &changes)
        .await
        .unwrap();
    assert_eq!(result.updated.len(), 2);
    assert_eq!(result.missing, vec![unknown.id]);
    let da2 = summary(a).await;
    assert_eq!(da2.summary.revision, da.summary.revision + 1);
    assert_eq!((da2.summary.rating, da2.summary.favorite), (4, true));
    assert_eq!(da2.tags, vec!["Familie".to_owned(), "Reisen/Italien/Rom".to_owned()]);

    // A stale revision is a conflict: nothing applied, current revision reported.
    let stale = f
        .catalog
        .update_assets(
            f.library,
            &[rev(&da)],
            &AssetChanges {
                rating: Some(1),
                ..AssetChanges::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(stale.conflicts, vec![rev(&da2)]);
    assert_eq!(summary(a).await.summary.rating, 4);

    // Same tag in another spelling is the same tag; the first spelling stays.
    let dc = summary(c).await;
    f.catalog
        .update_assets(
            f.library,
            &[rev(&dc)],
            &AssetChanges {
                flag: Some(Flag::Pick),
                add_tags: vec![tag("reisen/italien")],
                ..AssetChanges::default()
            },
        )
        .await
        .unwrap();
    let tags = f.catalog.list_tags(f.library).await.unwrap();
    let tags: Vec<(&str, u64)> = tags.iter().map(|t| (t.path.as_str(), t.count)).collect();
    assert_eq!(
        tags,
        vec![("Familie", 2), ("reisen/italien", 1), ("Reisen/Italien/Rom", 2)]
    );

    // Filters: rating, favourite, flag, tag including descendants.
    let ids = |filter: TimelineFilter| {
        let catalog = &f.catalog;
        let library = f.library;
        async move {
            let mut ids: Vec<AssetId> = catalog
                .list_assets(library, &filter, &PageStart::Beginning, 50)
                .await
                .unwrap()
                .items
                .into_iter()
                .map(|s| s.id)
                .collect();
            ids.sort();
            ids
        }
    };
    let sorted = |mut v: Vec<AssetId>| {
        v.sort();
        v
    };
    let with = |edit: fn(&mut TimelineFilter)| {
        let mut filter = all();
        edit(&mut filter);
        filter
    };
    assert_eq!(ids(with(|f| f.min_rating = Some(4))).await, sorted(vec![a, b]));
    assert_eq!(ids(with(|f| f.favorite = true)).await, sorted(vec![a, b]));
    assert_eq!(ids(with(|f| f.flag = Some(Flag::Pick))).await, vec![c]);
    assert_eq!(
        ids(with(|f| f.tag = Some(TagPath::new("REISEN/Italien").unwrap()))).await,
        sorted(vec![a, b, c]),
        "tag filter includes tags below it, case-insensitive"
    );
    assert_eq!(
        ids(with(|f| f.tag = Some(TagPath::new("Reisen/Italien/Rom").unwrap()))).await,
        sorted(vec![a, b])
    );
    assert_eq!(
        ids(with(|f| f.tag = Some(TagPath::new("Reise").unwrap()))).await,
        vec![],
        "no prefix match"
    );
    let days = f
        .catalog
        .timeline_days(f.library, &with(|f| f.favorite = true))
        .await
        .unwrap();
    assert_eq!(
        days.iter().map(|d| d.count).sum::<u64>(),
        2,
        "filtered summary is counted live"
    );

    // Removing the last use of a tag deletes it.
    let dc = summary(c).await;
    f.catalog
        .update_assets(
            f.library,
            &[rev(&dc)],
            &AssetChanges {
                remove_tags: vec![tag("Reisen/Italien")],
                ..AssetChanges::default()
            },
        )
        .await
        .unwrap();
    assert!(summary(c).await.tags.is_empty());
    let paths: Vec<String> = f
        .catalog
        .list_tags(f.library)
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.path)
        .collect();
    assert_eq!(paths, vec!["Familie".to_owned(), "Reisen/Italien/Rom".to_owned()]);
}

#[tokio::test]
async fn albums_nest_in_folders_and_change_only_with_the_current_revision() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (a, _) = add(&f, job, "a.jpg", "2024:01:01 10:00:00", 1).await;
    let (b, _) = add(&f, job, "b.jpg", "2024:01:02 10:00:00", 2).await;
    let cat = &f.catalog;
    let name = |n: &str| AlbumName::new(n).unwrap();
    let travel = cat
        .insert_album(f.library, None, AlbumKind::Folder, &name("Reisen"))
        .await
        .unwrap();
    let italy = cat
        .insert_album(f.library, Some(travel), AlbumKind::Folder, &name("Italien"))
        .await
        .unwrap();
    let rome = cat
        .insert_album(f.library, Some(italy), AlbumKind::Album, &name("Rom 2024"))
        .await
        .unwrap();
    let best = cat
        .insert_album(f.library, None, AlbumKind::Album, &name("Beste"))
        .await
        .unwrap();

    // Names are unique among siblings, case-insensitively; elsewhere they may repeat.
    let dup = cat
        .insert_album(f.library, Some(italy), AlbumKind::Album, &name("ROM 2024"))
        .await;
    assert!(matches!(dup, Err(AppError::Conflict(_))), "{dup:?}");
    cat.insert_album(f.library, None, AlbumKind::Album, &name("Rom 2024"))
        .await
        .unwrap();
    // Albums hold media, not albums.
    let inside = cat
        .insert_album(f.library, Some(rome), AlbumKind::Album, &name("x"))
        .await;
    assert!(matches!(inside, Err(AppError::InvalidInput(_))), "{inside:?}");

    // Media in several albums, no copies; unknown media are reported.
    let unknown = AssetId::new();
    let r = cat
        .change_album_items(f.library, rome, &[a, b, unknown], &[])
        .await
        .unwrap();
    assert_eq!((r.added, r.removed, r.missing.clone()), (2, 0, vec![unknown]));
    let r = cat.change_album_items(f.library, rome, &[a], &[]).await.unwrap();
    assert_eq!(r.added, 0, "already contained");
    cat.change_album_items(f.library, best, &[a], &[]).await.unwrap();
    let mut albums_of_a = cat.get_asset(a).await.unwrap().unwrap().albums;
    albums_of_a.sort();
    let mut expected = vec![rome, best];
    expected.sort();
    assert_eq!(albums_of_a, expected);
    let in_rome = TimelineFilter {
        album: Some(rome),
        ..TimelineFilter::default()
    };
    let page = cat
        .list_assets(f.library, &in_rome, &PageStart::Beginning, 10)
        .await
        .unwrap();
    assert_eq!(page.total, Some(2));
    let days = cat.timeline_days(f.library, &in_rome).await.unwrap();
    assert_eq!(days.len(), 2);
    let r = cat.change_album_items(f.library, rome, &[], &[b]).await.unwrap();
    assert_eq!(r.removed, 1);
    assert_eq!(cat.get_album(rome).await.unwrap().unwrap().count, 1);

    // Rename and move with the current revision; a stale one is a conflict.
    let current = cat.get_album(rome).await.unwrap().unwrap();
    cat.update_album(
        rome,
        &AlbumUpdate {
            revision: current.revision,
            name: Some(name("Rom")),
            parent: Some(Some(travel)),
            cover: None,
        },
    )
    .await
    .unwrap();
    let moved = cat.get_album(rome).await.unwrap().unwrap();
    assert_eq!(
        (moved.name.as_str(), moved.parent_id, moved.revision),
        ("Rom", Some(travel), current.revision + 1)
    );
    let stale = cat
        .update_album(
            rome,
            &AlbumUpdate {
                revision: current.revision,
                name: Some(name("Roma")),
                parent: None,
                cover: None,
            },
        )
        .await;
    assert!(matches!(stale, Err(AppError::Conflict(_))), "{stale:?}");
    assert!(matches!(
        cat.delete_album(rome, current.revision).await,
        Err(AppError::Conflict(_))
    ));

    // A folder cannot move into itself or below itself.
    let travel_rev = cat.get_album(travel).await.unwrap().unwrap().revision;
    for target in [travel, italy] {
        let cycle = cat
            .update_album(
                travel,
                &AlbumUpdate {
                    revision: travel_rev,
                    name: None,
                    parent: Some(Some(target)),
                    cover: None,
                },
            )
            .await;
        assert!(matches!(cycle, Err(AppError::InvalidInput(_))), "{cycle:?}");
    }
    // Move to the top level.
    let italy_rev = cat.get_album(italy).await.unwrap().unwrap().revision;
    cat.update_album(
        italy,
        &AlbumUpdate {
            revision: italy_rev,
            name: None,
            parent: Some(None),
            cover: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(cat.get_album(italy).await.unwrap().unwrap().parent_id, None);

    // A folder with albums is not deleted; deleting an album keeps its media.
    let travel_rev = cat.get_album(travel).await.unwrap().unwrap().revision;
    assert!(matches!(
        cat.delete_album(travel, travel_rev).await,
        Err(AppError::Conflict(_))
    ));
    cat.delete_album(rome, moved.revision).await.unwrap();
    assert!(cat.get_album(rome).await.unwrap().is_none());
    assert!(cat.get_asset(a).await.unwrap().is_some());
    assert_eq!(cat.get_asset(a).await.unwrap().unwrap().albums, vec![best]);
    cat.delete_album(travel, travel_rev).await.unwrap();
    let names: Vec<String> = cat
        .list_albums(f.library)
        .await
        .unwrap()
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert_eq!(names, vec!["Beste", "Italien", "Rom 2024"]);
}

#[tokio::test]
async fn album_folders_are_nested_at_most_twenty_levels() {
    let f = fixture().await;
    let cat = &f.catalog;
    let mut parent = None;
    for level in 1..=20 {
        let name = AlbumName::new(&format!("level {level}")).unwrap();
        parent = Some(
            cat.insert_album(f.library, parent, AlbumKind::Folder, &name)
                .await
                .unwrap(),
        );
    }
    let deeper = cat
        .insert_album(
            f.library,
            parent,
            AlbumKind::Album,
            &AlbumName::new("too deep").unwrap(),
        )
        .await;
    assert!(matches!(deeper, Err(AppError::InvalidInput(_))), "{deeper:?}");
}

/// Inserts an asset with the given camera, lens and location on `root`.
#[allow(clippy::too_many_arguments)]
async fn add_shot(
    f: &Fixture,
    job: JobId,
    root: StorageRootId,
    path: &str,
    exif: &str,
    format: MediaFormat,
    n: u32,
    camera: Option<&str>,
    lens: Option<&str>,
    gps: Option<(f64, f64)>,
) -> AssetId {
    let metadata = ExtractedMetadata {
        camera_make: camera.map(|_| "Maker".to_owned()),
        camera_model: camera.map(str::to_owned),
        lens_model: lens.map(str::to_owned),
        gps,
        ..ExtractedMetadata::default()
    };
    let asset = NewAsset {
        id: AssetId::new(),
        library_id: f.library,
        kind: format.kind(),
        format,
        metadata,
        capture_time: CaptureTime::from_exif(exif, None, CaptureTimeSource::ExifOriginal).unwrap(),
    };
    let location = NewLocation {
        id: LocationId::new(),
        asset_id: asset.id,
        storage_root_id: root,
        relative_path: RelativeMediaPath::new(path).unwrap(),
        size_bytes: 1000,
        modified_at: mtime(1_700_000_000),
        content_sha256: sha(n),
        metadata_version: 1,
        sidecar: None,
    };
    f.catalog
        .insert_asset_with_location(&asset, &location, job)
        .await
        .unwrap();
    asset.id
}

#[tokio::test]
async fn smart_rules_combine_criteria_with_bound_values() {
    let f = fixture().await;
    let cat = &f.catalog;
    let job = scan_job(&f).await;
    let drive = StorageRoot {
        id: StorageRootId::new(),
        location: "/drive".into(),
        display_name: "drive".into(),
        ..f.root.clone()
    };
    cat.insert_storage_root(&drive).await.unwrap();
    let here = f.root.id;
    let zurich = Some((47.37, 8.54));
    let a = add_shot(
        &f,
        job,
        here,
        "a.jpg",
        "2024:01:01 10:00:00",
        MediaFormat::Jpeg,
        1,
        Some("X100V"),
        Some("23mm F2"),
        zurich,
    )
    .await;
    let b = add_shot(
        &f,
        job,
        here,
        "b.heic",
        "2024:06:01 10:00:00",
        MediaFormat::Heif,
        2,
        Some("iPhone 15"),
        None,
        None,
    )
    .await;
    let c = add_shot(
        &f,
        job,
        here,
        "c.mp4",
        "2023:12:31 23:59:59",
        MediaFormat::Mp4,
        3,
        None,
        None,
        None,
    )
    .await;
    let d = add_shot(
        &f,
        job,
        drive.id,
        "d.jpg",
        "2024:03:01 23:59:59",
        MediaFormat::Jpeg,
        4,
        Some("X100V"),
        None,
        None,
    )
    .await;
    cat.set_root_availability(drive.id, Availability::Offline)
        .await
        .unwrap();
    let version = |id: AssetId| async move {
        let r = cat.get_asset(id).await.unwrap().unwrap().summary.revision;
        AssetVersion { id, revision: r }
    };
    let changes = |rating: u8, favorite: bool, tags: &[&str]| AssetChanges {
        rating: Some(rating),
        favorite: Some(favorite),
        add_tags: tags.iter().map(|t| tag(t)).collect(),
        ..AssetChanges::default()
    };
    cat.update_assets(f.library, &[version(a).await], &changes(5, true, &["Reisen/Italien"]))
        .await
        .unwrap();
    cat.update_assets(f.library, &[version(b).await], &changes(3, false, &["Reisen"]))
        .await
        .unwrap();

    let matches = |rule: SmartRule| async move {
        let filter = TimelineFilter {
            rule: Some(rule),
            ..TimelineFilter::default()
        };
        let page = cat
            .list_assets(f.library, &filter, &PageStart::Beginning, 50)
            .await
            .unwrap();
        let days = cat.timeline_days(f.library, &filter).await.unwrap();
        let total: u64 = days.iter().map(|d| d.count).sum();
        assert_eq!(page.total, Some(total), "page total and day counts agree");
        page.items.iter().map(|i| i.id).collect::<HashSet<_>>()
    };
    let set = |ids: &[AssetId]| ids.iter().copied().collect::<HashSet<_>>();
    let rule = SmartRule::default;

    assert_eq!(
        matches(SmartRule {
            cameras: vec!["X100V".into()],
            ..rule()
        })
        .await,
        set(&[a, d])
    );
    assert_eq!(
        matches(SmartRule {
            formats: vec![MediaFormat::Heif, MediaFormat::Mp4],
            ..rule()
        })
        .await,
        set(&[b, c])
    );
    assert_eq!(
        matches(SmartRule {
            lenses: vec!["23mm F2".into()],
            ..rule()
        })
        .await,
        set(&[a])
    );
    // Whole local days, both ends inclusive.
    assert_eq!(
        matches(SmartRule {
            captured_from: Some("2024-01-01".into()),
            captured_to: Some("2024-03-01".into()),
            ..rule()
        })
        .await,
        set(&[a, d])
    );
    assert_eq!(
        matches(SmartRule {
            captured_to: Some("2023-12-31".into()),
            ..rule()
        })
        .await,
        set(&[c])
    );
    assert_eq!(
        matches(SmartRule {
            location: Some(LocationRule::Known),
            ..rule()
        })
        .await,
        set(&[a])
    );
    assert_eq!(
        matches(SmartRule {
            location: Some(LocationRule::Unknown),
            ..rule()
        })
        .await,
        set(&[b, c, d])
    );
    assert_eq!(
        matches(SmartRule {
            kind: Some(KindFilter::Videos),
            ..rule()
        })
        .await,
        set(&[c])
    );
    assert_eq!(
        matches(SmartRule {
            min_rating: Some(3),
            ..rule()
        })
        .await,
        set(&[a, b])
    );
    assert_eq!(
        matches(SmartRule {
            favorite: true,
            ..rule()
        })
        .await,
        set(&[a])
    );
    // Tags include the tags below them; several tags must all be present.
    assert_eq!(
        matches(SmartRule {
            tags: vec!["reisen".into()],
            ..rule()
        })
        .await,
        set(&[a, b])
    );
    assert_eq!(
        matches(SmartRule {
            tags: vec!["Reisen".into(), "Reisen/Italien".into()],
            ..rule()
        })
        .await,
        set(&[a])
    );
    assert_eq!(
        matches(SmartRule {
            availability: Some(OnlineRule::Offline),
            ..rule()
        })
        .await,
        set(&[d])
    );
    assert_eq!(
        matches(SmartRule {
            availability: Some(OnlineRule::Online),
            ..rule()
        })
        .await,
        set(&[a, b, c])
    );
    assert_eq!(
        matches(SmartRule {
            storage_roots: vec![drive.id],
            ..rule()
        })
        .await,
        set(&[d])
    );
    // Criteria combine with AND.
    assert_eq!(
        matches(SmartRule {
            cameras: vec!["X100V".into()],
            availability: Some(OnlineRule::Online),
            ..rule()
        })
        .await,
        set(&[a])
    );
    // Values are bound, never spliced into SQL.
    assert!(
        matches(SmartRule {
            cameras: vec!["x' OR 1=1 --".into()],
            ..rule()
        })
        .await
        .is_empty()
    );

    // Facets: most frequent first.
    let facets = cat.facets(f.library, 10).await.unwrap();
    assert_eq!(
        facets
            .cameras
            .first()
            .map(|c| (c.model.as_str(), c.make.as_deref(), c.count)),
        Some(("X100V", Some("Maker"), 2))
    );
    assert_eq!(facets.lenses.len(), 1);
    assert_eq!(
        facets.formats.first().map(|c| (c.format, c.count)),
        Some((MediaFormat::Jpeg, 2))
    );
}

#[tokio::test]
async fn smart_albums_change_only_with_the_current_revision() {
    let f = fixture().await;
    let cat = &f.catalog;
    let name = |n: &str| AlbumName::new(n).unwrap();
    let favourites = SmartRule {
        favorite: true,
        ..SmartRule::default()
    };
    let id = cat
        .insert_smart_album(f.library, &name("Beste Bilder"), &favourites)
        .await
        .unwrap();
    let dup = cat
        .insert_smart_album(f.library, &name("BESTE bilder"), &favourites)
        .await;
    assert!(matches!(dup, Err(AppError::Conflict(_))), "{dup:?}");
    let stored = cat.get_smart_album(id).await.unwrap().unwrap();
    assert_eq!((stored.revision, &stored.rule), (1, &favourites));

    let videos = SmartRule {
        kind: Some(KindFilter::Videos),
        ..SmartRule::default()
    };
    let update = SmartAlbumUpdate {
        revision: 1,
        name: Some(name("Videos")),
        rule: Some(videos.clone()),
    };
    cat.update_smart_album(id, &update).await.unwrap();
    let stale = cat.update_smart_album(id, &update).await;
    assert!(matches!(stale, Err(AppError::Conflict(_))), "{stale:?}");
    let stored = cat.get_smart_album(id).await.unwrap().unwrap();
    assert_eq!(
        (stored.revision, stored.name.as_str(), &stored.rule),
        (2, "Videos", &videos)
    );
    assert_eq!(cat.list_smart_albums(f.library).await.unwrap().len(), 1);

    let stale = cat.delete_smart_album(id, 1).await;
    assert!(matches!(stale, Err(AppError::Conflict(_))), "{stale:?}");
    cat.delete_smart_album(id, 2).await.unwrap();
    assert!(cat.get_smart_album(id).await.unwrap().is_none());
    let gone = cat.delete_smart_album(id, 2).await;
    assert!(matches!(gone, Err(AppError::NotFound(_))), "{gone:?}");
}

#[tokio::test]
async fn trash_hides_media_everywhere_and_purge_only_removes_trashed_ones() {
    let f = fixture().await;
    let cat = &f.catalog;
    let job = scan_job(&f).await;
    let (a, _) = add(&f, job, "a.jpg", "2024:01:01 10:00:00", 1).await;
    let (b, _) = add(&f, job, "x/b.jpg", "2024:01:01 11:00:00", 2).await;
    let (c, _) = add(&f, job, "c.jpg", "2024:01:02 10:00:00", 3).await;
    let album = cat
        .insert_album(f.library, None, AlbumKind::Album, &AlbumName::new("Rom").unwrap())
        .await
        .unwrap();
    cat.change_album_items(f.library, album, &[a, b], &[]).await.unwrap();
    let rev = cat.get_asset(b).await.unwrap().unwrap().summary.revision;
    cat.update_assets(
        f.library,
        &[AssetVersion { id: b, revision: rev }],
        &AssetChanges {
            add_tags: vec![tag("Reisen")],
            ..AssetChanges::default()
        },
    )
    .await
    .unwrap();
    let total = |filter: TimelineFilter| async move {
        let days = cat.timeline_days(f.library, &filter).await.unwrap();
        let page = cat
            .list_assets(f.library, &filter, &PageStart::Beginning, 50)
            .await
            .unwrap();
        let sum: u64 = days.iter().map(|d| d.count).sum();
        assert_eq!(page.total, Some(sum));
        assert_eq!(page.items.len() as u64, sum);
        sum
    };
    let trash = || TimelineFilter {
        trash: true,
        ..TimelineFilter::default()
    };

    // Trash b: hidden from the library (maintained day counts), albums, tags, folders.
    let unknown = AssetId::new();
    assert_eq!(
        cat.set_trashed(f.library, &[b, unknown], Some(OffsetDateTime::now_utc()))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        cat.set_trashed(f.library, &[b], Some(OffsetDateTime::now_utc()))
            .await
            .unwrap(),
        0,
        "already trashed"
    );
    assert_eq!(total(all()).await, 2);
    assert_eq!(
        total(TimelineFilter {
            kind: Some(KindFilter::Photos),
            ..all()
        })
        .await,
        2
    );
    assert_eq!(
        total(TimelineFilter {
            album: Some(album),
            ..all()
        })
        .await,
        1
    );
    assert_eq!(total(trash()).await, 1);
    assert_eq!(cat.get_album(album).await.unwrap().unwrap().count, 1);
    assert_eq!(cat.list_tags(f.library).await.unwrap()[0].count, 0);
    let folders = cat.folder_counts(f.root.id).await.unwrap();
    assert!(folders.iter().all(|c| c.path != "x"), "{folders:?}");
    let detail = cat.get_asset(b).await.unwrap().unwrap();
    assert!(detail.summary.trashed_at.is_some());
    assert!(detail.summary.revision > rev, "trashing is a change of the asset");

    // Restore brings everything back.
    assert_eq!(cat.set_trashed(f.library, &[b], None).await.unwrap(), 1);
    assert_eq!(total(all()).await, 3);
    assert_eq!(cat.get_album(album).await.unwrap().unwrap().count, 2);
    assert_eq!(total(trash()).await, 0);

    // Purge removes only trashed media and remembers their files.
    cat.set_trashed(f.library, &[a, b], Some(OffsetDateTime::now_utc()))
        .await
        .unwrap();
    assert_eq!(
        cat.purge_trashed(f.library, &[a, c]).await.unwrap(),
        1,
        "c is not in the trash"
    );
    assert!(cat.get_asset(a).await.unwrap().is_none());
    assert!(cat.get_asset(c).await.unwrap().is_some());
    let path = RelativeMediaPath::new("a.jpg").unwrap();
    let excluded = cat.find_exclusion(f.root.id, &path).await.unwrap().unwrap();
    assert_eq!(
        (excluded.size_bytes, excluded.modified_at),
        (1001, mtime(1_700_000_001))
    );
    assert!(cat.find_location(f.root.id, &path).await.unwrap().is_none());
    assert_eq!(cat.get_album(album).await.unwrap().unwrap().count, 0);
    assert_eq!(cat.trashed_assets(f.library, None, 10).await.unwrap(), vec![b]);
    let past = OffsetDateTime::now_utc() - time::Duration::days(1);
    assert!(cat.trashed_assets(f.library, Some(past), 10).await.unwrap().is_empty());
    let long_ago = OffsetDateTime::now_utc() - time::Duration::days(40);
    cat.set_trashed(f.library, &[c], Some(long_ago)).await.unwrap();
    let cutoff = OffsetDateTime::now_utc() - time::Duration::days(30);
    assert_eq!(cat.trashed_assets(f.library, Some(cutoff), 10).await.unwrap(), vec![c]);
    cat.set_trashed(f.library, &[c], None).await.unwrap();
    assert_eq!(total(all()).await, 1);
    cat.remove_exclusion(f.root.id, &path).await.unwrap();
    assert!(cat.find_exclusion(f.root.id, &path).await.unwrap().is_none());

    cat.set_trash_retention(f.library, 7).await.unwrap();
    assert_eq!(
        cat.get_library(f.library).await.unwrap().unwrap().trash_retention_days,
        7
    );
}

/// LIB-03.3: text search over paths, tags, albums, camera, lens and format,
/// kept current by triggers, combinable with other filters.
#[tokio::test]
async fn text_search_finds_paths_tags_albums_and_cameras_and_stays_current() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let root = f.root.id;
    let rome = add_shot(
        &f,
        job,
        root,
        "2024/Roma/IMG_0001.jpg",
        "2024:05:01 10:00:00",
        MediaFormat::Jpeg,
        1,
        Some("EOS R5"),
        Some("RF 24-70mm"),
        None,
    )
    .await;
    let zurich = add_shot(
        &f,
        job,
        root,
        "2023/Zürich See/DSC_0002.jpg",
        "2023:05:01 10:00:00",
        MediaFormat::Jpeg,
        2,
        Some("X-T5"),
        None,
        None,
    )
    .await;
    let video = add_shot(
        &f,
        job,
        root,
        "clips/a.mp4",
        "2022:05:01 10:00:00",
        MediaFormat::Mp4,
        3,
        None,
        None,
        None,
    )
    .await;
    let cat = &f.catalog;
    let find = |text: &'static str| {
        let filter = TimelineFilter {
            search: Some(SearchTerms::parse(text).unwrap()),
            ..TimelineFilter::default()
        };
        async move {
            let page = cat
                .list_assets(f.library, &filter, &PageStart::Beginning, 50)
                .await
                .unwrap();
            let days = cat.timeline_days(f.library, &filter).await.unwrap();
            let ids: HashSet<AssetId> = page.items.iter().map(|a| a.id).collect();
            assert_eq!(days.iter().map(|d| d.count).sum::<u64>(), ids.len() as u64, "{text}");
            ids
        }
    };
    let set = |ids: &[AssetId]| ids.iter().copied().collect::<HashSet<_>>();

    // Paths (folder and file names), case- and accent-insensitive; substrings.
    assert_eq!(find("roma").await, set(&[rome]));
    assert_eq!(find("img_00").await, set(&[rome]));
    assert_eq!(find("zurich see").await, set(&[zurich]));
    assert_eq!(find("2024 img").await, set(&[rome]));
    // Camera, lens, format.
    assert_eq!(find("eos").await, set(&[rome]));
    assert_eq!(find("24-70").await, set(&[rome]));
    assert_eq!(find("mp4").await, set(&[video]));
    // Short terms (no index) still filter; every term must match.
    assert_eq!(find("T5").await, set(&[zurich]));
    assert_eq!(find("roma x-t5").await, set(&[]));
    // FTS5 syntax is literal text.
    assert_eq!(find("\"roma\" OR NEAR(").await, set(&[]));

    // Tags and albums, also after changes.
    let r = cat.get_asset(rome).await.unwrap().unwrap();
    cat.update_assets(
        f.library,
        &[AssetVersion {
            id: rome,
            revision: r.summary.revision,
        }],
        &AssetChanges {
            add_tags: vec![tag("Reisen/Italien")],
            ..AssetChanges::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(find("italien").await, set(&[rome]));
    let album = cat
        .insert_album(
            f.library,
            None,
            AlbumKind::Album,
            &AlbumName::new("Sommerferien").unwrap(),
        )
        .await
        .unwrap();
    cat.change_album_items(f.library, album, &[zurich], &[]).await.unwrap();
    assert_eq!(find("sommer").await, set(&[zurich]));
    let rev = cat
        .list_albums(f.library)
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.id == album)
        .unwrap()
        .revision;
    cat.update_album(
        album,
        &AlbumUpdate {
            revision: rev,
            name: Some(AlbumName::new("Herbst").unwrap()),
            parent: None,
            cover: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(find("sommer").await, set(&[]));
    assert_eq!(find("herbst").await, set(&[zurich]));
    cat.change_album_items(f.library, album, &[], &[zurich]).await.unwrap();
    assert_eq!(find("herbst").await, set(&[]));
    let r = cat.get_asset(rome).await.unwrap().unwrap();
    cat.update_assets(
        f.library,
        &[AssetVersion {
            id: rome,
            revision: r.summary.revision,
        }],
        &AssetChanges {
            remove_tags: vec![tag("Reisen/Italien")],
            ..AssetChanges::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(find("italien").await, set(&[]));

    // Combined with another filter, and with the trash.
    let videos_only = TimelineFilter {
        kind: Some(KindFilter::Videos),
        search: Some(SearchTerms::parse("2024").unwrap()),
        ..TimelineFilter::default()
    };
    assert!(
        cat.list_assets(f.library, &videos_only, &PageStart::Beginning, 50)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    cat.set_trashed(f.library, &[rome], Some(OffsetDateTime::now_utc()))
        .await
        .unwrap();
    assert_eq!(find("roma").await, set(&[]));
    cat.purge_trashed(f.library, &[rome]).await.unwrap();
    assert_eq!(find("eos").await, set(&[]));
}

#[tokio::test]
async fn albums_keep_a_manual_order_and_a_cover() {
    let f = fixture().await;
    let job = scan_job(&f).await;
    let mut ids = Vec::new();
    for n in 1..=5u32 {
        let (id, _) = add(&f, job, &format!("{n}.jpg"), &format!("2024:01:0{n} 10:00:00"), n).await;
        ids.push(id);
    }
    let [a, b, c, d, e] = ids[..] else { unreachable!() };
    let cat = &f.catalog;
    let album = cat
        .insert_album(f.library, None, AlbumKind::Album, &AlbumName::new("Auswahl").unwrap())
        .await
        .unwrap();
    // Appended in the order added (also one at a time).
    cat.change_album_items(f.library, album, &[c, a, e], &[]).await.unwrap();
    cat.change_album_items(f.library, album, &[b, d], &[]).await.unwrap();
    let manual = TimelineFilter {
        album: Some(album),
        order: TimelineOrder::Manual,
        ..TimelineFilter::default()
    };
    let read = |filter: TimelineFilter| async move {
        let mut out = Vec::new();
        let mut start = PageStart::Beginning;
        loop {
            let page = cat.list_assets(f.library, &filter, &start, 2).await.unwrap();
            out.extend(page.items.iter().map(|i| i.id));
            match page.next_cursor {
                Some(next) => start = PageStart::Cursor(next),
                None => return out,
            }
        }
    };
    assert_eq!(read(manual.clone()).await, vec![c, a, e, b, d]);
    // One group without a date; random access by offset.
    let days = cat.timeline_days(f.library, &manual).await.unwrap();
    assert_eq!(
        days,
        vec![DayCount {
            day: String::new(),
            count: 5
        }]
    );
    let at = PageStart::Day {
        day: String::new(),
        offset: 3,
    };
    let page = cat.list_assets(f.library, &manual, &at, 10).await.unwrap();
    assert_eq!(page.items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![b, d]);
    // The cover defaults to the first medium in album order.
    let al = cat.get_album(album).await.unwrap().unwrap();
    assert_eq!((al.cover_id, al.cover_chosen), (Some(c), false));

    // Move b and d before a; the revision is checked.
    let rev = al.revision;
    let move_bd = AlbumReorder {
        revision: rev,
        items: vec![d, b],
        before: Some(a),
    };
    assert_eq!(cat.reorder_album_items(album, &move_bd).await.unwrap(), 2);
    assert_eq!(read(manual.clone()).await, vec![c, d, b, a, e]);
    let stale = cat.reorder_album_items(album, &move_bd).await;
    assert!(matches!(stale, Err(AppError::Conflict(_))), "{stale:?}");
    let rev = cat.get_album(album).await.unwrap().unwrap().revision;
    assert_eq!(rev, al.revision + 1);
    // To the end; media not in the album are skipped; bad anchors are refused.
    let other = AssetId::new();
    let to_end = AlbumReorder {
        revision: rev,
        items: vec![c, other],
        before: None,
    };
    assert_eq!(cat.reorder_album_items(album, &to_end).await.unwrap(), 1);
    assert_eq!(read(manual.clone()).await, vec![d, b, a, e, c]);
    let rev = rev + 1;
    for before in [Some(other), Some(c)] {
        let bad = AlbumReorder {
            revision: rev,
            items: vec![c],
            before,
        };
        let r = cat.reorder_album_items(album, &bad).await;
        assert!(matches!(r, Err(AppError::InvalidInput(_))), "{r:?}");
    }

    // A chosen cover must be in the album.
    let set_cover = |revision, cover| AlbumUpdate {
        revision,
        name: None,
        parent: None,
        cover,
    };
    let r = cat.update_album(album, &set_cover(rev, Some(Some(other)))).await;
    assert!(matches!(r, Err(AppError::InvalidInput(_))), "{r:?}");
    cat.update_album(album, &set_cover(rev, Some(Some(e)))).await.unwrap();
    let al = cat.get_album(album).await.unwrap().unwrap();
    assert_eq!((al.cover_id, al.cover_chosen), (Some(e), true));
    // A trashed cover falls back to the first medium, and returns when restored.
    cat.set_trashed(f.library, &[e], Some(OffsetDateTime::now_utc()))
        .await
        .unwrap();
    let al = cat.get_album(album).await.unwrap().unwrap();
    assert_eq!((al.cover_id, al.cover_chosen, al.count), (Some(d), false, 4));
    // The manual order skips trashed media.
    assert_eq!(read(manual.clone()).await, vec![d, b, a, c]);
    cat.set_trashed(f.library, &[e], None).await.unwrap();
    assert_eq!(cat.get_album(album).await.unwrap().unwrap().cover_id, Some(e));
    // Removing it from the album forgets the choice, even when added again
    // (then at the end).
    cat.change_album_items(f.library, album, &[], &[e]).await.unwrap();
    cat.change_album_items(f.library, album, &[e], &[]).await.unwrap();
    let al = cat.get_album(album).await.unwrap().unwrap();
    assert_eq!((al.cover_id, al.cover_chosen), (Some(d), false));
    assert_eq!(read(manual.clone()).await, vec![d, b, a, c, e]);
    // Purging a chosen cover from the catalog clears it.
    cat.update_album(album, &set_cover(al.revision, Some(Some(b))))
        .await
        .unwrap();
    cat.set_trashed(f.library, &[b], Some(OffsetDateTime::now_utc()))
        .await
        .unwrap();
    cat.purge_trashed(f.library, &[b]).await.unwrap();
    let al = cat.get_album(album).await.unwrap().unwrap();
    assert_eq!((al.cover_id, al.cover_chosen), (Some(d), false));
    // Back to the first medium on request.
    cat.update_album(album, &set_cover(al.revision, Some(None)))
        .await
        .unwrap();
    // The manual order needs an album.
    let no_album = TimelineFilter {
        order: TimelineOrder::Manual,
        ..TimelineFilter::default()
    };
    let r = cat.list_assets(f.library, &no_album, &PageStart::Beginning, 10).await;
    assert!(matches!(r, Err(AppError::InvalidInput(_))), "{r:?}");
}

/// EDIT-01, CAT-06: old revisions beyond the limit are dropped; undo stops at
/// the oldest one kept instead of jumping to the original; purging the asset
/// removes its edits.
#[tokio::test]
async fn edit_history_is_bounded_and_purged_with_the_asset() {
    use imgstow_application::edit::EditStep;
    use imgstow_domain::EditRecipe;
    let f = fixture().await;
    let job = scan_job(&f).await;
    let (asset, _) = add(&f, job, "a.jpg", "2020:01:01 10:00:00", 1).await;
    let c = &f.catalog;
    let mut v = c.create_edit_variant(asset, "Edit", None, 5).await.unwrap();
    for i in 1..=5 {
        let mut recipe = EditRecipe::default();
        recipe.light.exposure = i as f32 / 10.0;
        v = c.save_edit(v.id, v.revision, &recipe, 3).await.unwrap();
    }
    assert_eq!((v.head, v.latest, v.oldest), (5, 5, 3));
    assert_eq!(c.edit_history(v.id).await.unwrap().len(), 3);
    v = c.step_edit(v.id, v.revision, EditStep::Undo).await.unwrap();
    v = c.step_edit(v.id, v.revision, EditStep::Undo).await.unwrap();
    assert_eq!(v.head, 3);
    assert!((v.recipe.light.exposure - 0.3).abs() < 1e-6);
    assert!(!v.can_undo(), "revision 2 is gone; the original is not one step away");
    assert!(c.step_edit(v.id, v.revision, EditStep::Undo).await.is_err());

    for n in 0..4 {
        c.create_edit_variant(asset, &format!("V{n}"), None, 5).await.unwrap();
    }
    let err = c.create_edit_variant(asset, "One too many", None, 5).await.unwrap_err();
    assert!(matches!(err, imgstow_application::AppError::Conflict(_)), "{err:?}");

    c.set_trashed(f.library, &[asset], Some(OffsetDateTime::now_utc()))
        .await
        .unwrap();
    assert_eq!(c.purge_trashed(f.library, &[asset]).await.unwrap(), 1);
    assert!(c.edit_variants(asset).await.unwrap().is_empty());
    assert!(c.edit_history(v.id).await.is_err());
}
