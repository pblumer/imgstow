//! Contract tests of the S3 provider (QA-03, STO-02) against an S3 server
//! started in the test process (`s3s-fs`, ADR 0047): access checks, listing
//! with pagination, filters and sidecars, downloads with SHA-256, the
//! originals cache, range-limited reads, exports and availability.

use imgstow_application::AppError;
use imgstow_application::model::{ProviderKind, StorageRoot};
use imgstow_application::ports::{ScanEvent, StorageProvider};
use imgstow_application::s3::{S3Connection, S3Credentials, Secret};
use imgstow_domain::{AccessMode, Availability, RelativeMediaPath, ScanFilter, StorageRootId};
use imgstow_storage_s3::testing::{ACCESS_KEY, SECRET_KEY, TestServer};
use imgstow_storage_s3::{EndpointPolicy, S3Options, S3Storage};
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use tokio_util::sync::CancellationToken;

const SECRET: &str = SECRET_KEY;
const BUCKET: &str = "photos";

type Server = TestServer;

async fn put(server: &Server, key: &str, bytes: &[u8]) {
    server.put(BUCKET, key, bytes).await;
}

fn connection(server: &Server, prefix: &str) -> S3Connection {
    S3Connection {
        endpoint: Some(server.endpoint()),
        region: "us-east-1".into(),
        bucket: BUCKET.into(),
        prefix: prefix.into(),
        path_style: true,
        credential_id: StorageRootId::new().to_string(),
    }
}

fn credentials(secret: &str) -> S3Credentials {
    S3Credentials {
        access_key_id: ACCESS_KEY.into(),
        secret_access_key: Secret::new(secret),
    }
}

fn root(connection: S3Connection) -> StorageRoot {
    StorageRoot {
        id: StorageRootId::new(),
        library_id: imgstow_domain::LibraryId::new(),
        provider: ProviderKind::S3,
        location: connection.location(),
        display_name: "photos".into(),
        access_mode: AccessMode::ReadOnly,
        availability: Availability::Online,
        created_at: time::OffsetDateTime::now_utc(),
        last_scan_at: None,
        scan_filter: ScanFilter::default(),
        auto_scan_minutes: None,
        connection: Some(connection),
    }
}

struct Setup {
    server: Server,
    storage: S3Storage,
    data: tempfile::TempDir,
}

async fn setup(options: impl FnOnce(&mut S3Options)) -> Setup {
    let server = TestServer::start().await;
    server.create_bucket(BUCKET).await;
    let data = tempfile::tempdir().unwrap();
    let mut opts = S3Options::new(data.path().join("secrets"), data.path().join("cache"));
    options(&mut opts);
    Setup {
        storage: S3Storage::new(opts),
        server,
        data,
    }
}

async fn scan(storage: &S3Storage, root: &StorageRoot) -> Vec<ScanEvent> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let task = {
        let root = root.clone();
        async move { storage.scan(&root, tx, CancellationToken::new()).await }
    };
    let collect = async {
        let mut out = Vec::new();
        while let Some(event) = rx.recv().await {
            out.push(event);
        }
        out
    };
    let (result, events) = tokio::join!(task, collect);
    result.unwrap();
    events
}

fn path(p: &str) -> RelativeMediaPath {
    RelativeMediaPath::new(p).unwrap()
}

#[tokio::test]
async fn access_is_checked_before_credentials_are_kept() {
    let s = setup(|_| {}).await;
    let c = connection(&s.server, "");
    let err = s
        .storage
        .connect_s3(&c, &credentials("wrong-secret"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)), "{err:?}");
    assert!(
        !s.data
            .path()
            .join("secrets")
            .join(format!("s3-{}.json", c.credential_id))
            .exists()
    );

    let mut missing = c.clone();
    missing.bucket = "no-such-bucket".into();
    let err = s.storage.connect_s3(&missing, &credentials(SECRET)).await.unwrap_err();
    assert!(matches!(err, AppError::NotFound(_)), "{err:?}");

    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let stored = std::fs::read_to_string(
        s.data
            .path()
            .join("secrets")
            .join(format!("s3-{}.json", c.credential_id)),
    )
    .unwrap();
    assert!(stored.contains(SECRET));
    s.storage.check_available(&root(c.clone())).await.unwrap();

    // No local endpoints where the policy closes private networks.
    let closed = S3Storage::new(S3Options {
        endpoints: EndpointPolicy {
            allow_private: false,
            allow_http: false,
        },
        ..S3Options::new(s.data.path().join("s2"), s.data.path().join("c2"))
    });
    let err = closed.connect_s3(&c, &credentials(SECRET)).await.unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)), "{err:?}");
}

#[tokio::test]
async fn listing_pages_through_the_prefix_with_filters_and_sidecars() {
    let s = setup(|o| o.list_page_size = 2).await;
    let admin = &s.server;
    for key in [
        "lib/2024/a.jpg",
        "lib/2024/a.jpg.xmp",
        "lib/2024/b.JPG",
        "lib/2024/b.XMP",
        "lib/2024/notes.txt",
        "lib/2024/.hidden.jpg",
        "lib/.thumbs/c.jpg",
        "lib/@eaDir/d.jpg",
        "lib/raw/e.mp4",
        "lib/skip/f.png",
        "lib/top.png",
        "other/g.jpg",
    ] {
        put(admin, key, key.as_bytes()).await;
    }
    let c = connection(&s.server, "lib/");
    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let mut root = root(c);
    root.scan_filter = ScanFilter {
        include: Vec::new(),
        exclude: vec!["skip".into()],
    };
    let events = scan(&s.storage, &root).await;
    let mut files: Vec<(String, Option<String>, u64)> = events
        .iter()
        .filter_map(|e| match e {
            ScanEvent::File(f) => Some((
                f.path.as_str().to_owned(),
                f.sidecar.as_ref().map(|s| s.path.as_str().to_owned()),
                f.size_bytes,
            )),
            _ => None,
        })
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            ("2024/a.jpg".to_owned(), Some("2024/a.jpg.xmp".to_owned()), 14),
            ("2024/b.JPG".to_owned(), Some("2024/b.XMP".to_owned()), 14),
            ("raw/e.mp4".to_owned(), None, 13),
            ("top.png".to_owned(), None, 11),
        ]
    );
    let listed = s.storage.usage().requests.load(Ordering::Relaxed);
    assert!(listed >= 6, "11 objects in pages of 2: {listed} requests");
}

#[tokio::test]
async fn downloads_are_hashed_cached_and_checked_for_changes() {
    let s = setup(|_| {}).await;
    let admin = &s.server;
    let first = vec![7u8; 300_000];
    put(admin, "p/x.jpg", &first).await;
    let c = connection(&s.server, "p/");
    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let root = root(c);
    let x = path("x.jpg");

    let sha = s.storage.sha256(&root, &x).await.unwrap();
    assert_eq!(sha, hex::encode(Sha256::digest(&first)));
    let downloaded = s.storage.usage().bytes_downloaded.load(Ordering::Relaxed);
    assert_eq!(downloaded, 300_000);
    // The metadata reader asks for the file next: no second download.
    let file = s.storage.local_file(&root, &x).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), first);
    assert!(file.starts_with(s.data.path().join("cache")));
    assert_eq!(s.storage.sha256(&root, &x).await.unwrap(), sha);
    assert_eq!(s.storage.usage().bytes_downloaded.load(Ordering::Relaxed), 300_000);

    // A changed object is downloaded again.
    let second = vec![9u8; 1000];
    put(admin, "p/x.jpg", &second).await;
    let file = s.storage.local_file(&root, &x).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), second);
    assert_eq!(s.storage.stat_file(&root, &x).await.unwrap().unwrap().0, 1000);
    assert_eq!(s.storage.stat_file(&root, &path("gone.jpg")).await.unwrap(), None);
    assert!(matches!(
        s.storage.local_file(&root, &path("gone.jpg")).await,
        Err(AppError::NotFound(_))
    ));
    let leftovers: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".part"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn the_cache_stays_within_its_budget() {
    let s = setup(|o| o.cache_budget_bytes = 250_000).await;
    let admin = &s.server;
    for name in ["a", "b", "c"] {
        put(admin, &format!("{name}.jpg"), &vec![1u8; 100_000]).await;
    }
    let c = connection(&s.server, "");
    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let root = root(c);
    let mut files = Vec::new();
    for name in ["a", "b", "c"] {
        files.push(
            s.storage
                .local_file(&root, &path(&format!("{name}.jpg")))
                .await
                .unwrap(),
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(!files[0].exists(), "the least recently used original is removed");
    assert!(files[1].exists() && files[2].exists());
}

#[tokio::test]
async fn sidecars_are_read_up_to_their_limit_and_exports_are_copies() {
    let s = setup(|_| {}).await;
    let admin = &s.server;
    put(admin, "a.jpg.xmp", &[b'x'; 2000]).await;
    put(admin, "a.jpg", b"jpeg bytes").await;
    let c = connection(&s.server, "");
    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let root = root(c);
    assert_eq!(
        s.storage
            .read_sidecar(&root, &path("a.jpg.xmp"), 4096)
            .await
            .unwrap()
            .len(),
        2000
    );
    assert!(matches!(
        s.storage.read_sidecar(&root, &path("a.jpg.xmp"), 100).await,
        Err(AppError::InvalidInput(_))
    ));
    let out = tempfile::tempdir().unwrap();
    let sum = s
        .storage
        .copy_into_export(&root, &path("a.jpg"), out.path(), "originals/a.jpg")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sum.sha256, hex::encode(Sha256::digest(b"jpeg bytes")));
    assert_eq!(
        std::fs::read(out.path().join("originals/a.jpg")).unwrap(),
        b"jpeg bytes"
    );
    let again = s
        .storage
        .copy_into_export(&root, &path("a.jpg"), out.path(), "originals/a.jpg")
        .await
        .unwrap();
    assert!(again.is_err(), "never over an existing file");
    let missing = s
        .storage
        .copy_into_export(&root, &path("b.jpg"), out.path(), "b.jpg")
        .await
        .unwrap();
    assert!(missing.is_err());
}

#[tokio::test]
async fn a_stopped_service_is_unavailable_not_missing() {
    let s = setup(|_| {}).await;
    put(&s.server, "a.jpg", b"x").await;
    let c = connection(&s.server, "");
    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let root = root(c);
    s.storage.check_available(&root).await.unwrap();
    let Setup {
        server,
        storage,
        data: _data,
    } = s;
    drop(server);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let err = storage.check_available(&root).await.unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
    let err = storage.local_file(&root, &path("a.jpg")).await.unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
}

/// Transient faults of the service are retried (the SDK's standard retry,
/// three attempts); lasting faults are `Unavailable`, never "missing", and
/// leave nothing half-written in the cache (M4 robustness).
#[tokio::test]
async fn busy_services_are_retried_and_lasting_faults_are_unavailable() {
    let s = setup(|_| {}).await;
    let bytes = b"photo bytes".repeat(1000);
    put(&s.server, "a.jpg", &bytes).await;
    let c = connection(&s.server, "");
    s.storage.connect_s3(&c, &credentials(SECRET)).await.unwrap();
    let root = root(c);

    // Two refusals in a row: the third attempt succeeds.
    s.server.fail_next(Some("GetObject"), 2);
    let (before, _) = s.server.requests();
    let local = s.storage.local_file(&root, &path("a.jpg")).await.unwrap();
    assert_eq!(std::fs::read(&local).unwrap(), bytes);
    let (after, refused) = s.server.requests();
    assert_eq!(refused, 2);
    assert!(after - before >= 3, "retried: {} requests", after - before);

    // The listing pages are retried in the same way.
    s.server.fail_next(Some("ListObjectsV2"), 2);
    let events = scan(&s.storage, &root).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ScanEvent::File(f) if f.path.as_str() == "a.jpg")),
        "{events:?}"
    );

    // A lasting fault: unavailable, and the cache keeps nothing.
    s.server.fail_next(None, 1000);
    let err = s.storage.local_file(&root, &path("a.jpg")).await.unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
    let err = s.storage.check_available(&root).await.unwrap_err();
    assert!(matches!(err, AppError::Unavailable(_)), "{err:?}");
    let cached: Vec<_> = walk_files(&s.data.path().join("cache"));
    assert!(cached.iter().all(|p| !p.ends_with(".part")), "{cached:?}");

    // When the service is back, everything works again.
    s.server.fail_next(None, 0);
    let local = s.storage.local_file(&root, &path("a.jpg")).await.unwrap();
    assert_eq!(std::fs::read(&local).unwrap(), bytes);
}

fn walk_files(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                out.push(e.path().to_string_lossy().into_owned());
            }
        }
    }
    out
}
