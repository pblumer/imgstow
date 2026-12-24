//! Integration tests of the catalog against real databases: every case runs
//! on SQLite (a file in a temporary directory) and on PostgreSQL (a fresh
//! database per test, ADR 0063).
//!
//! PostgreSQL needs `IMGSTOW_TEST_POSTGRES`, a connection string of a role that
//! may create databases on a throw-away server; `scripts/with-postgres.sh`
//! starts one with the installed `pg_ctl`. Without it the PostgreSQL cases are
//! skipped, unless `IMGSTOW_REQUIRE_POSTGRES=1` (CI) makes that a failure.

mod sqlite {
    use imgstow_catalog::SqliteCatalog as Catalog;

    type Guard = tempfile::TempDir;

    async fn fresh() -> Option<(Guard, Catalog)> {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path()).await.unwrap();
        Some((dir, catalog))
    }

    include!("catalog/cases.rs");

    #[tokio::test]
    async fn reopening_applies_migrations_once_and_db_is_consistent() {
        let dir = tempfile::tempdir().unwrap();
        let first = Catalog::open(dir.path()).await.unwrap();
        first.close().await;
        let second = Catalog::open(dir.path()).await.unwrap();
        assert!(second.integrity_check().await.unwrap().is_empty());
        assert!(second.list_libraries().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn backup_is_a_consistent_openable_copy() {
        let f = fixture().await.unwrap();
        let job = scan_job(&f).await;
        for n in 0..3 {
            add(&f, job, &format!("{n}.jpg"), "2023:01:01 10:00:00", n).await;
        }
        let target_dir = tempfile::tempdir().unwrap();
        let target = target_dir.path().join(imgstow_catalog::CATALOG_FILE);
        f.catalog.backup_to(&target).await.unwrap();
        assert!(matches!(f.catalog.backup_to(&target).await, Err(AppError::Conflict(_))));

        let restored = Catalog::open(target_dir.path()).await.unwrap();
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
    async fn a_data_directory_is_used_by_one_catalog_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let first = Catalog::open(dir.path()).await.unwrap();
        let second = Catalog::open(dir.path()).await;
        assert!(
            matches!(&second, Err(AppError::Conflict(m)) if m.contains("another imgstow process")),
            "{second:?}"
        );
        // A clone shares the lock; closing releases it.
        let clone = first.clone();
        clone.close().await;
        let reopened = Catalog::open(dir.path()).await.unwrap();
        assert!(reopened.integrity_check().await.unwrap().is_empty());
        drop(first);
    }

    /// Needs a mounted network share, which only CI has (macOS over NFS,
    /// Windows over a mapped drive): `IMGSTOW_TEST_NETWORK_DIR` names a
    /// writable folder on it.
    #[tokio::test]
    async fn a_data_folder_on_a_network_share_is_refused() {
        let Some(share) = std::env::var_os("IMGSTOW_TEST_NETWORK_DIR") else {
            eprintln!("skipped: IMGSTOW_TEST_NETWORK_DIR is not set");
            return;
        };
        let dir = std::path::Path::new(&share).join("catalog");
        let opened = Catalog::open(&dir).await;
        assert!(
            matches!(&opened, Err(AppError::Unsupported(m)) if m.contains("network file system")),
            "{opened:?}"
        );
        eprintln!("{}", opened.unwrap_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing was written");
    }
}

mod postgres {
    use imgstow_catalog::PostgresCatalog as Catalog;

    type Guard = ();

    async fn fresh() -> Option<(Guard, Catalog)> {
        let catalog = imgstow_catalog::postgres::testing::fresh_catalog().await?;
        Some(((), catalog))
    }

    include!("catalog/cases.rs");

    /// One server at a time uses a catalog database and a data directory: a
    /// second one would recover jobs the first is still running.
    #[tokio::test]
    async fn a_second_server_cannot_open_the_same_catalog() {
        let Some(server) = imgstow_catalog::postgres::testing::server() else {
            return;
        };
        let admin = imgstow_catalog::postgres::options(&server).unwrap();
        let name = format!("imgstow_test_lock_{}", std::process::id());
        imgstow_catalog::postgres::create_database(&admin, &name).await.unwrap();
        let mut url = url::Url::parse(&server).unwrap();
        url.set_path(&format!("/{name}"));
        let first_dir = tempfile::tempdir().unwrap();
        let second_dir = tempfile::tempdir().unwrap();

        let first = Catalog::open(url.as_str(), first_dir.path()).await.unwrap();
        let again = Catalog::open(url.as_str(), second_dir.path()).await;
        let Err(err) = again else {
            panic!("a second server opened the catalog")
        };
        assert!(err.to_string().contains("another imgstow server"), "{err}");
        let same_dir = Catalog::open(url.as_str(), first_dir.path()).await;
        assert!(same_dir.is_err(), "the data directory is locked as well");

        first.close().await;
        let later = Catalog::open(url.as_str(), second_dir.path()).await.unwrap();
        later.close().await;
    }
}
