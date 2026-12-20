//! Contract tests of managed S3 storage (QA-03, STO-02, ADR 0048) against an
//! S3 server in the test process: set-up only in an empty place, identity
//! marker, imports staged locally and published with checksums without ever
//! replacing an object, a retry recognising its own upload, multipart uploads,
//! deletions only of the checked object, sidecars, and nothing written below
//! referenced storage.

use imgstow_application::AppError;
use imgstow_application::model::{FileDeletion, ProviderKind, StorageRoot};
use imgstow_application::ports::{RootMarker, StorageProvider};
use imgstow_application::s3::{S3Connection, S3Credentials, Secret};
use imgstow_domain::{AccessMode, Availability, RelativeMediaPath, ScanFilter, StorageRootId};
use imgstow_storage_s3::testing::{ACCESS_KEY, SECRET_KEY, TestServer};
use imgstow_storage_s3::{S3Options, S3Storage};
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;

const BUCKET: &str = "library";

struct Setup {
    server: TestServer,
    storage: S3Storage,
    data: tempfile::TempDir,
}

async fn setup(part_size: u64) -> Setup {
    let server = TestServer::start().await;
    server.create_bucket(BUCKET).await;
    let data = tempfile::tempdir().unwrap();
    let mut options = S3Options::new(data.path().join("secrets"), data.path().join("cache/originals"));
    options.part_size = part_size;
    Setup {
        storage: S3Storage::new(options),
        server,
        data,
    }
}

/// A root on `prefix`, connected (credentials kept) and not yet prepared.
async fn root(setup: &Setup, prefix: &str, access: AccessMode) -> StorageRoot {
    let connection = S3Connection {
        endpoint: Some(setup.server.endpoint()),
        region: "us-east-1".into(),
        bucket: BUCKET.into(),
        prefix: prefix.into(),
        path_style: true,
        credential_id: StorageRootId::new().to_string(),
    };
    let credentials = S3Credentials {
        access_key_id: ACCESS_KEY.into(),
        secret_access_key: Secret::new(SECRET_KEY),
    };
    setup.storage.connect_s3(&connection, &credentials).await.unwrap();
    StorageRoot {
        id: StorageRootId::new(),
        library_id: imgstow_domain::LibraryId::new(),
        provider: ProviderKind::S3,
        location: connection.location(),
        display_name: "library".into(),
        access_mode: access,
        availability: Availability::Online,
        created_at: time::OffsetDateTime::now_utc(),
        last_scan_at: None,
        scan_filter: ScanFilter::default(),
        auto_scan_minutes: None,
        connection: Some(connection),
    }
}

fn rel(path: &str) -> RelativeMediaPath {
    RelativeMediaPath::new(path).unwrap()
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Writes `bytes` to a local file and stages it for `target`.
async fn stage(setup: &Setup, target: &StorageRoot, staging: &str, bytes: &[u8]) -> String {
    let file = setup.data.path().join(format!("source-{staging}"));
    std::fs::write(&file, bytes).unwrap();
    setup.storage.stage_file(&file, target, staging).await.unwrap()
}

async fn object(setup: &Setup, key: &str) -> Option<Vec<u8>> {
    match setup.server.client().get_object().bucket(BUCKET).key(key).send().await {
        Ok(out) => Some(out.body.collect().await.unwrap().into_bytes().to_vec()),
        Err(_) => None,
    }
}

async fn keys(setup: &Setup, prefix: &str) -> Vec<String> {
    let out = setup
        .server
        .client()
        .list_objects_v2()
        .bucket(BUCKET)
        .prefix(prefix)
        .send()
        .await
        .unwrap();
    out.contents()
        .iter()
        .filter_map(|o| o.key().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn managed_storage_starts_empty_and_carries_its_marker() {
    let s = setup(16 << 20).await;
    s.server.put(BUCKET, "taken/photo.jpg", b"someone's").await;
    let taken = root(&s, "taken/", AccessMode::ReadWrite).await;
    assert!(matches!(
        s.storage.prepare_managed_root(&taken).await,
        Err(AppError::Conflict(_))
    ));
    assert_eq!(object(&s, "taken/photo.jpg").await.as_deref(), Some(&b"someone's"[..]));

    let managed = root(&s, "imgstow/", AccessMode::ReadWrite).await;
    assert_eq!(s.storage.root_marker(&managed).await.unwrap(), RootMarker::Missing);
    s.storage.prepare_managed_root(&managed).await.unwrap();
    assert_eq!(s.storage.root_marker(&managed).await.unwrap(), RootMarker::Matches);
    // The probe leaves nothing behind; the work area is hidden from scans.
    assert_eq!(keys(&s, "imgstow/").await, vec!["imgstow/.imgstow/root".to_owned()]);
    assert_eq!(s.storage.writable_space(&managed).await.unwrap(), None);
    assert_eq!(keys(&s, "imgstow/").await.len(), 1);

    // The same place for another root: it belongs to the first one.
    let other = root(&s, "imgstow/", AccessMode::ReadWrite).await;
    assert!(matches!(
        s.storage.root_marker(&other).await.unwrap(),
        RootMarker::Other(_)
    ));
    assert!(matches!(
        s.storage.prepare_managed_root(&other).await,
        Err(AppError::Conflict(_))
    ));
}

#[tokio::test]
async fn referenced_storage_is_never_written() {
    let s = setup(16 << 20).await;
    s.server.put(BUCKET, "ref/a.jpg", b"original").await;
    let referenced = root(&s, "ref/", AccessMode::ReadOnly).await;
    assert!(!s.storage.capabilities(AccessMode::ReadOnly).write);
    let file = s.data.path().join("x");
    std::fs::write(&file, b"x").unwrap();
    let refused = [
        s.storage.prepare_managed_root(&referenced).await.err(),
        s.storage.stage_file(&file, &referenced, "a1").await.err(),
        s.storage.publish_staged(&referenced, "a1", &rel("b.jpg")).await.err(),
        s.storage
            .write_sidecar(&referenced, &rel("a.xmp"), b"<x/>".to_vec())
            .await
            .err(),
        s.storage
            .delete_managed_file(&referenced, &rel("a.jpg"), 8, None)
            .await
            .err(),
        s.storage.writable_space(&referenced).await.err(),
    ];
    for err in refused {
        assert!(matches!(err, Some(AppError::Forbidden(_))), "{err:?}");
    }
    assert_eq!(keys(&s, "ref/").await, vec!["ref/a.jpg".to_owned()]);
}

#[tokio::test]
async fn imports_are_published_once_without_replacing_anything() {
    let s = setup(16 << 20).await;
    let managed = root(&s, "lib/", AccessMode::ReadWrite).await;
    s.storage.prepare_managed_root(&managed).await.unwrap();
    let bytes = b"the photo's bytes".to_vec();

    assert_eq!(stage(&s, &managed, "item-1", &bytes).await, sha(&bytes));
    assert_eq!(
        s.storage.staged_sha256(&managed, "item-1").await.unwrap().as_deref(),
        Some(sha(&bytes).as_str())
    );
    s.storage
        .publish_staged(&managed, "item-1", &rel("2024/photo.jpg"))
        .await
        .unwrap();
    assert_eq!(object(&s, "lib/2024/photo.jpg").await, Some(bytes.clone()));
    // The staged file became the cached original: reading downloads nothing.
    assert_eq!(s.storage.staged_sha256(&managed, "item-1").await.unwrap(), None);
    let downloaded = s.storage.usage().bytes_downloaded.load(Ordering::Relaxed);
    let local = s.storage.local_file(&managed, &rel("2024/photo.jpg")).await.unwrap();
    assert_eq!(std::fs::read(local).unwrap(), bytes);
    assert_eq!(s.storage.usage().bytes_downloaded.load(Ordering::Relaxed), downloaded);

    // A crash after the upload, before the journal noted it: the retry stages
    // the same file again and recognises its own object.
    stage(&s, &managed, "item-1", &bytes).await;
    s.storage
        .publish_staged(&managed, "item-1", &rel("2024/photo.jpg"))
        .await
        .unwrap();

    // Other content for a taken key: refused, the object stays as it was.
    stage(&s, &managed, "item-2", b"another photo").await;
    let refused = s
        .storage
        .publish_staged(&managed, "item-2", &rel("2024/photo.jpg"))
        .await;
    assert!(matches!(refused, Err(AppError::Conflict(_))), "{refused:?}");
    assert_eq!(object(&s, "lib/2024/photo.jpg").await, Some(bytes.clone()));
    // An object someone else put there is not taken for imgstow's either.
    s.server.put(BUCKET, "lib/2024/theirs.jpg", b"another photo").await;
    let refused = s
        .storage
        .publish_staged(&managed, "item-2", &rel("2024/theirs.jpg"))
        .await;
    assert!(matches!(refused, Err(AppError::Conflict(_))), "{refused:?}");
    s.storage.discard_staged(&managed, "item-2").await.unwrap();
    s.storage.discard_staged(&managed, "item-2").await.unwrap();
    assert_eq!(s.storage.staged_sha256(&managed, "item-2").await.unwrap(), None);
    assert!(s.storage.staged_sha256(&managed, "../x").await.is_err());
}

#[tokio::test]
async fn large_files_are_uploaded_in_checked_parts() {
    // S3's smallest part (5 MiB): 11 MiB in three parts.
    let s = setup(5 << 20).await;
    let managed = root(&s, "", AccessMode::ReadWrite).await;
    s.storage.prepare_managed_root(&managed).await.unwrap();
    let bytes: Vec<u8> = (0..11u32 << 20).map(|i| (i % 251) as u8).collect();
    stage(&s, &managed, "big", &bytes).await;
    let uploaded = s.storage.usage().bytes_uploaded.load(Ordering::Relaxed);
    s.storage
        .publish_staged(&managed, "big", &rel("video.mp4"))
        .await
        .unwrap();
    assert_eq!(
        s.storage.usage().bytes_uploaded.load(Ordering::Relaxed) - uploaded,
        bytes.len() as u64
    );
    let stored = object(&s, "video.mp4").await.unwrap();
    assert_eq!(sha(&stored), sha(&bytes));
    assert_eq!(
        s.storage.sha256(&managed, &rel("video.mp4")).await.unwrap(),
        sha(&bytes)
    );
    // Taken: a second multipart upload to the key is not completed.
    stage(&s, &managed, "big2", &bytes[..6 << 20]).await;
    assert!(matches!(
        s.storage.publish_staged(&managed, "big2", &rel("video.mp4")).await,
        Err(AppError::Conflict(_))
    ));
    assert_eq!(sha(&object(&s, "video.mp4").await.unwrap()), sha(&bytes));
}

#[tokio::test]
async fn only_the_checked_object_is_deleted_and_sidecars_are_written_whole() {
    let s = setup(16 << 20).await;
    let managed = root(&s, "lib/", AccessMode::ReadWrite).await;
    s.storage.prepare_managed_root(&managed).await.unwrap();
    stage(&s, &managed, "one", b"twelve bytes").await;
    s.storage.publish_staged(&managed, "one", &rel("a.jpg")).await.unwrap();
    let (size, modified) = s.storage.stat(&managed, &rel("a.jpg")).await.unwrap();
    assert_eq!(size, 12);

    let changed = s
        .storage
        .delete_managed_file(&managed, &rel("a.jpg"), 13, modified)
        .await
        .unwrap();
    assert_eq!(changed, FileDeletion::Changed);
    assert!(object(&s, "lib/a.jpg").await.is_some());
    let deleted = s
        .storage
        .delete_managed_file(&managed, &rel("a.jpg"), size, modified)
        .await
        .unwrap();
    assert_eq!(deleted, FileDeletion::Deleted);
    assert!(object(&s, "lib/a.jpg").await.is_none());
    let gone = s
        .storage
        .delete_managed_file(&managed, &rel("a.jpg"), size, modified)
        .await
        .unwrap();
    assert_eq!(gone, FileDeletion::Gone);

    let written = s
        .storage
        .write_sidecar(&managed, &rel("b.jpg.xmp"), b"<x:xmpmeta/>".to_vec())
        .await
        .unwrap();
    assert_eq!(written.size_bytes, 12);
    assert!(written.modified_at.is_some());
    s.storage
        .write_sidecar(&managed, &rel("b.jpg.xmp"), b"<x:xmpmeta>2</x:xmpmeta>".to_vec())
        .await
        .unwrap();
    assert_eq!(
        s.storage.read_sidecar(&managed, &rel("b.jpg.xmp"), 1024).await.unwrap(),
        b"<x:xmpmeta>2</x:xmpmeta>"
    );
}
