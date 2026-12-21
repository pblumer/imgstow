//! Timeline benchmark on synthetic catalog records (PERF-01, PERF-03).
//!
//! Generates N assets (default 100 000) in a fresh catalog, spread over 15
//! years with 5 % videos and one folder per month (`YYYY/MM`), then measures
//! the timeline queries the UI issues, warm, through the repository port:
//!
//! ```text
//! cargo run --release -p imgstow-catalog --example timeline_bench -- 1000000
//! ```
//!
//! Only catalog records are synthetic; no media files are involved.

use imgstow_application::model::*;
use imgstow_application::ports::CatalogRepository;
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{AccessMode, AlbumName, Availability, LibraryId, StorageRootId, TagPath};
use std::time::{Duration, Instant};
use time::OffsetDateTime;

const RUNS: usize = 30;

#[tokio::main]
async fn main() {
    let n: u64 = std::env::args()
        .nth(1)
        .map_or(100_000, |a| a.parse().expect("record count"));
    let dir = tempfile::tempdir().expect("temp dir");
    let catalog = SqliteCatalog::open(dir.path()).await.expect("catalog");
    let library = Library {
        id: LibraryId::new(),
        name: "bench".into(),
        trash_retention_days: 30,
        created_at: OffsetDateTime::now_utc(),
        role: None,
    };
    catalog.create_library(&library).await.unwrap();
    let root = StorageRoot {
        id: StorageRootId::new(),
        library_id: library.id,
        provider: ProviderKind::Filesystem,
        location: "/bench".into(),
        display_name: "bench".into(),
        access_mode: AccessMode::ReadOnly,
        availability: Availability::Online,
        created_at: OffsetDateTime::now_utc(),
        last_scan_at: None,
        scan_filter: imgstow_domain::ScanFilter::default(),
        auto_scan_minutes: None,
        connection: None,
    };
    catalog.insert_storage_root(&root).await.unwrap();

    let started = Instant::now();
    generate(dir.path(), library.id, root.id, n).await;
    println!("generated {n} records in {:.1} s", started.elapsed().as_secs_f64());

    let all = TimelineFilter::default();
    let days = catalog.timeline_days(library.id, &all).await.unwrap();
    let middle = &days[days.len() / 2];
    let videos = TimelineFilter {
        kind: Some(KindFilter::Videos),
        ..TimelineFilter::default()
    };
    let year = TimelineFilter {
        folder: Some(FolderFilter {
            root: root.id,
            path: "2017".into(),
            recursive: true,
        }),
        ..TimelineFilter::default()
    };
    let month = TimelineFilter {
        folder: Some(FolderFilter {
            root: root.id,
            path: "2017/06".into(),
            recursive: false,
        }),
        ..TimelineFilter::default()
    };
    let jump = PageStart::Day {
        day: middle.day.clone(),
        offset: (middle.count / 2) as u32,
    };
    let after_jump = catalog
        .list_assets(library.id, &all, &jump, 200)
        .await
        .unwrap()
        .next_cursor
        .map(PageStart::Cursor)
        .unwrap_or_default();

    println!(
        "{} days with media; middle day {} ({} items)",
        days.len(),
        middle.day,
        middle.count
    );
    println!("{:<44} {:>9} {:>9} {:>9}", "query (warm, ms)", "p50", "p95", "max");
    let cat = &catalog;
    let lib = library.id;
    measure("timeline days, whole library", || async {
        cat.timeline_days(lib, &all).await.unwrap();
    })
    .await;
    measure("first page (200) + total", || async {
        cat.list_assets(lib, &all, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    measure("jump: middle day + offset (200)", || async {
        cat.list_assets(lib, &all, &jump, 200).await.unwrap();
    })
    .await;
    measure("next page by cursor after jump (200)", || async {
        cat.list_assets(lib, &all, &after_jump, 200).await.unwrap();
    })
    .await;
    let oldest = TimelineFilter {
        order: TimelineOrder::Oldest,
        ..TimelineFilter::default()
    };
    measure("oldest first: days", || async {
        cat.timeline_days(lib, &oldest).await.unwrap();
    })
    .await;
    measure("oldest first: first page + total", || async {
        cat.list_assets(lib, &oldest, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    measure("videos: days", || async {
        cat.timeline_days(lib, &videos).await.unwrap();
    })
    .await;
    measure("videos: first page + total", || async {
        cat.list_assets(lib, &videos, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    measure("folder 2017 (recursive): days", || async {
        cat.timeline_days(lib, &year).await.unwrap();
    })
    .await;
    measure("folder 2017 (recursive): first page + total", || async {
        cat.list_assets(lib, &year, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    measure("folder 2017/06: days", || async {
        cat.timeline_days(lib, &month).await.unwrap();
    })
    .await;
    measure("folder 2017/06: first page + total", || async {
        cat.list_assets(lib, &month, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;

    // Ratings, favourites and tags (ADR 0012).
    let five = TimelineFilter {
        min_rating: Some(5),
        ..TimelineFilter::default()
    };
    let favorites = TimelineFilter {
        favorite: true,
        ..TimelineFilter::default()
    };
    measure("5 stars: days", || async {
        cat.timeline_days(lib, &five).await.unwrap();
    })
    .await;
    measure("5 stars: first page + total", || async {
        cat.list_assets(lib, &five, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    measure("favourites: days", || async {
        cat.timeline_days(lib, &favorites).await.unwrap();
    })
    .await;
    // One batch of 5000 media (the largest the API accepts) gets a tag.
    let mut items: Vec<AssetVersion> = Vec::new();
    let mut at = PageStart::Beginning;
    while items.len() < 5000 {
        let page = cat.list_assets(lib, &all, &at, 1000).await.unwrap();
        items.extend(page.items.iter().map(|a| AssetVersion {
            id: a.id,
            revision: a.revision,
        }));
        match page.next_cursor {
            Some(cursor) => at = PageStart::Cursor(cursor),
            None => break,
        }
    }
    let started = Instant::now();
    let result = cat
        .update_assets(
            lib,
            &items,
            &AssetChanges {
                rating: Some(3),
                add_tags: vec![TagPath::new("Bench/Tag").unwrap()],
                ..AssetChanges::default()
            },
        )
        .await
        .unwrap();
    println!(
        "{:<48} {:>8.1} ms ({} updated)",
        "batch change of 5000 (rating + tag)",
        started.elapsed().as_secs_f64() * 1000.0,
        result.updated.len()
    );
    let tagged = TimelineFilter {
        tag: Some(TagPath::new("Bench").unwrap()),
        ..TimelineFilter::default()
    };
    measure("tag Bench (5000): days", || async {
        cat.timeline_days(lib, &tagged).await.unwrap();
    })
    .await;
    measure("tag Bench (5000): first page + total", || async {
        cat.list_assets(lib, &tagged, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;

    // An album with the same 5000 media (ADR 0013).
    let album = cat
        .insert_album(lib, None, AlbumKind::Album, &AlbumName::new("Bench").unwrap())
        .await
        .unwrap();
    let ids: Vec<_> = items.iter().map(|i| i.id).collect();
    let started = Instant::now();
    cat.change_album_items(lib, album, &ids, &[]).await.unwrap();
    println!(
        "{:<48} {:>8.1} ms",
        "add 5000 media to an album",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let in_album = TimelineFilter {
        album: Some(album),
        ..TimelineFilter::default()
    };
    measure("album (5000): days", || async {
        cat.timeline_days(lib, &in_album).await.unwrap();
    })
    .await;
    measure("album (5000): first page + total", || async {
        cat.list_assets(lib, &in_album, &PageStart::Beginning, 200)
            .await
            .unwrap();
    })
    .await;
    // The album in its manual order (ADR 0023): first page, a page deep
    // inside, and moving 100 media to the front.
    let manual = TimelineFilter {
        album: Some(album),
        order: TimelineOrder::Manual,
        ..TimelineFilter::default()
    };
    measure("album (5000) manual: days", || async {
        cat.timeline_days(lib, &manual).await.unwrap();
    })
    .await;
    measure("album (5000) manual: first page + total", || async {
        cat.list_assets(lib, &manual, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    measure("album (5000) manual: page at offset 4500", || async {
        let at = PageStart::Day {
            day: String::new(),
            offset: 4500,
        };
        cat.list_assets(lib, &manual, &at, 200).await.unwrap();
    })
    .await;
    let started = Instant::now();
    let revision = cat.get_album(album).await.unwrap().unwrap().revision;
    let change = imgstow_application::model::AlbumReorder {
        revision,
        items: ids[4000..4100].to_vec(),
        before: Some(ids[0]),
    };
    cat.reorder_album_items(album, &change).await.unwrap();
    println!(
        "{:<48} {:>8.1} ms",
        "move 100 of 5000 media to the front",
        started.elapsed().as_secs_f64() * 1000.0
    );
    measure("albums list", || async {
        cat.list_albums(lib).await.unwrap();
    })
    .await;

    // Text search (LIB-03.3): a rare file name, a common folder, a term that
    // matches everything plus a short one, and the tag/album name.
    for (name, text) in [
        ("search 'IMG_4711' (rare)", "IMG_4711"),
        ("search '2017' (1/15)", "2017"),
        ("search 'bench' (tag + album, 5000)", "bench"),
        ("search 'lens 2019'", "lens 2019"),
        ("search 'cam 3' (all + short term)", "cam 3"),
        ("search 'maker' (all)", "maker"),
    ] {
        let filter = TimelineFilter {
            search: Some(imgstow_domain::SearchTerms::parse(text).unwrap()),
            ..TimelineFilter::default()
        };
        measure(&format!("{name}: days"), || async {
            cat.timeline_days(lib, &filter).await.unwrap();
        })
        .await;
        measure(&format!("{name}: first page + total"), || async {
            cat.list_assets(lib, &filter, &PageStart::Beginning, 200).await.unwrap();
        })
        .await;
    }

    // Smart album rules (LIB-03.2) and the facets offered for them.
    measure("facets (cameras, lenses, formats)", || async {
        cat.facets(lib, 500).await.unwrap();
    })
    .await;
    let rules = [
        (
            "smart: one camera (1/8)",
            SmartRule {
                cameras: vec!["Cam 3".into()],
                ..SmartRule::default()
            },
        ),
        (
            "smart: 2017, photos, 4+ stars",
            SmartRule {
                kind: Some(KindFilter::Photos),
                captured_from: Some("2017-01-01".into()),
                captured_to: Some("2017-12-31".into()),
                min_rating: Some(4),
                ..SmartRule::default()
            },
        ),
        (
            "smart: camera + lens + location",
            SmartRule {
                cameras: vec!["Cam 0".into(), "Cam 4".into()],
                lenses: vec!["Lens 0".into()],
                location: Some(LocationRule::Known),
                ..SmartRule::default()
            },
        ),
        (
            "smart: storage root (all match)",
            SmartRule {
                storage_roots: vec![root.id],
                ..SmartRule::default()
            },
        ),
        (
            "smart: available (all match)",
            SmartRule {
                availability: Some(OnlineRule::Online),
                ..SmartRule::default()
            },
        ),
        (
            "smart: offline (none match)",
            SmartRule {
                availability: Some(OnlineRule::Offline),
                ..SmartRule::default()
            },
        ),
    ];
    for (name, rule) in rules {
        let filter = TimelineFilter {
            rule: Some(rule),
            ..TimelineFilter::default()
        };
        let filter = &filter;
        measure(&format!("{name}: days"), || async {
            cat.timeline_days(lib, filter).await.unwrap();
        })
        .await;
        measure(&format!("{name}: first page + total"), || async {
            cat.list_assets(lib, filter, &PageStart::Beginning, 200).await.unwrap();
        })
        .await;
    }

    // Trash (LIB-03.6): 1 % of the media in the trash.
    let trashed: Vec<_> = cat
        .list_assets(lib, &TimelineFilter::default(), &PageStart::Beginning, 200)
        .await
        .unwrap()
        .items
        .iter()
        .map(|a| a.id)
        .collect();
    let mut ids = Vec::new();
    for day in cat
        .timeline_days(lib, &TimelineFilter::default())
        .await
        .unwrap()
        .iter()
        .step_by(5)
    {
        let page = cat
            .list_assets(
                lib,
                &TimelineFilter::default(),
                &PageStart::Day {
                    day: day.day.clone(),
                    offset: 0,
                },
                20,
            )
            .await
            .unwrap();
        ids.extend(page.items.iter().map(|a| a.id));
        if ids.len() as u64 >= n / 100 {
            break;
        }
    }
    ids.extend(trashed);
    let started = Instant::now();
    for chunk in ids.chunks(5000) {
        cat.set_trashed(lib, chunk, Some(OffsetDateTime::now_utc()))
            .await
            .unwrap();
    }
    println!(
        "trashed {} media in {:.0} ms",
        ids.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    let trash = TimelineFilter {
        trash: true,
        ..TimelineFilter::default()
    };
    measure("with trash: timeline days, whole library", || async {
        cat.timeline_days(lib, &TimelineFilter::default()).await.unwrap();
    })
    .await;
    measure("with trash: first page (200) + total", || async {
        cat.list_assets(lib, &TimelineFilter::default(), &PageStart::Beginning, 200)
            .await
            .unwrap();
    })
    .await;
    measure("trash view: days", || async {
        cat.timeline_days(lib, &trash).await.unwrap();
    })
    .await;
    measure("trash view: first page + total", || async {
        cat.list_assets(lib, &trash, &PageStart::Beginning, 200).await.unwrap();
    })
    .await;
    let started = Instant::now();
    for chunk in ids.chunks(1000) {
        cat.purge_trashed(lib, chunk).await.unwrap();
    }
    println!(
        "purged {} media in {:.0} ms",
        ids.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    catalog.close().await;
}

async fn measure<F, Fut>(name: &str, run: F)
where
    F: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    run().await; // warm-up
    let mut times: Vec<Duration> = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        run().await;
        times.push(started.elapsed());
    }
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let p95 = times[(RUNS * 95).div_ceil(100) - 1];
    println!(
        "{name:<44} {:>9.2} {:>9.2} {:>9.2}",
        ms(times[RUNS / 2]),
        ms(p95),
        ms(times[RUNS - 1])
    );
}

/// Inserts `n` assets with one present location each, entirely in SQL (a
/// recursive CTE), so that generating a million records takes seconds.
async fn generate(data_dir: &std::path::Path, library: LibraryId, root: StorageRootId, n: u64) {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(data_dir.join(imgstow_catalog::CATALOG_FILE))
                .busy_timeout(Duration::from_secs(30)),
        )
        .await
        .expect("second connection");
    let now = "2026-01-01T00:00:00Z";
    // Capture times: 15 years from 2010; `(i * 7919) % n` decouples insertion
    // order (and ids) from time order.
    let span: i64 = 15 * 365 * 86_400;
    sqlx::query(
        "WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM seq WHERE i + 1 < ?1),
              gen AS (SELECT i,
                        strftime('%Y-%m-%dT%H:%M:%S', 1262304000 + ((i * 7919) % ?1) * ?2 / ?1, 'unixepoch') AS local,
                        CASE WHEN i % 20 = 0 THEN 'video' ELSE 'image' END AS kind
                        FROM seq)
         INSERT INTO assets
           (id, library_id, kind, format, capture_local, capture_offset, capture_source, capture_sort,
            width, height, orientation, duration_ms, created_at, updated_at)
         SELECT printf('%08x-0000-7000-8000-%012x', i, i), ?3, kind,
                CASE kind WHEN 'video' THEN 'mp4' ELSE 'jpeg' END,
                local, NULL, 'exif_original', local, 4000, 3000, 1,
                CASE kind WHEN 'video' THEN 15000 ELSE NULL END, ?4, ?4
           FROM gen",
    )
    .bind(n as i64)
    .bind(span)
    .bind(library.to_string())
    .bind(now)
    .execute(&pool)
    .await
    .expect("assets");
    sqlx::query(
        "INSERT INTO asset_locations
           (id, asset_id, storage_root_id, relative_path, collision_key, size_bytes, modified_at_ns,
            content_sha256, presence, last_seen_job, created_at, updated_at, parent_path, metadata_version)
         SELECT printf('%08x-0000-7000-9000-%012x', a.rowid, a.rowid), a.id, ?1,
                substr(a.capture_local, 1, 4) || '/' || substr(a.capture_local, 6, 2) || '/IMG_' || a.rowid || '.jpg',
                substr(a.capture_local, 1, 4) || '/' || substr(a.capture_local, 6, 2) || '/img_' || a.rowid || '.jpg',
                4000000, NULL, printf('%064x', a.rowid), 'present', NULL, ?2, ?2,
                substr(a.capture_local, 1, 4) || '/' || substr(a.capture_local, 6, 2), 1
           FROM assets a",
    )
    .bind(root.to_string())
    .bind(now)
    .execute(&pool)
    .await
    .expect("locations");
    // Organisation marks: ratings spread over 0..5, every 20th a favourite.
    // Camera metadata: 8 camera models, a lens on every third, a location on
    // every fourth medium.
    sqlx::query(
        "UPDATE assets SET rating = (rowid * 7) % 6, favorite = (rowid % 20 = 0),
            camera_make = 'Maker', camera_model = 'Cam ' || (rowid % 8),
            lens_model = CASE WHEN rowid % 3 = 0 THEN 'Lens ' || (rowid % 5) END,
            gps_latitude = CASE WHEN rowid % 4 = 0 THEN 47.0 END,
            gps_longitude = CASE WHEN rowid % 4 = 0 THEN 8.5 END",
    )
    .execute(&pool)
    .await
    .expect("marks");
    sqlx::query("ANALYZE").execute(&pool).await.expect("analyze");
    pool.close().await;
}
