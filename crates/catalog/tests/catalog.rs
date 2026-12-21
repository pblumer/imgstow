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
}

mod postgres {
    use imgstow_catalog::PostgresCatalog as Catalog;

    type Guard = ();

    async fn fresh() -> Option<(Guard, Catalog)> {
        let catalog = imgstow_catalog::postgres::testing::fresh_catalog().await?;
        Some(((), catalog))
    }

    include!("catalog/cases.rs");
}
