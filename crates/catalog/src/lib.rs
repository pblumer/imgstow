//! The catalog: the [`CatalogRepository`] on SQLite (desktop, home server) and
//! on PostgreSQL (cloud), see ADR 0063.
//!
//! The catalog is the authoritative relational view of libraries, originals and
//! jobs. It stores no original bytes and no thumbnails. Queries are built at
//! runtime (no compile-time `DATABASE_URL`). They are written once, in
//! `src/shared`, and compiled for each database: [`sqlite`] and [`postgres`]
//! include the same files with their own database types. Each database has its
//! own migrations (`migrations/sqlite`, `migrations/postgres`) with the same
//! version numbers.
//!
//! [`CatalogRepository`]: imgstow_application::ports::CatalogRepository

// The files of `src/shared` are compiled once per database on purpose: each
// instance gets the concrete types of its database (no generic bounds, no
// `Any` driver).
#![allow(clippy::duplicate_mod)]

pub mod operator;
pub mod postgres;
pub mod sqlite;

pub use postgres::Catalog as PostgresCatalog;
pub use sqlite::{CATALOG_FILE, Catalog as SqliteCatalog, LOCK_FILE};

/// The SQL dialect of a catalog instance, for the few statements that differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    Sqlite,
    Postgres,
}

#[cfg(test)]
mod tests {
    /// Every schema change adds a migration with the same number to both sets.
    #[test]
    fn both_migration_sets_end_at_the_same_version() {
        let newest = |m: &sqlx::migrate::Migrator| m.iter().map(|m| m.version).max();
        assert_eq!(newest(&crate::sqlite::MIGRATOR), newest(&crate::postgres::MIGRATOR));
    }
}

/// Catalogs for tests of other crates: SQLite by default, PostgreSQL with
/// `IMGSTOW_TEST_CATALOG=postgres` (and a server in `IMGSTOW_TEST_POSTGRES`,
/// see `scripts/with-postgres.sh`), so that the same suites run on both.
pub mod testing {
    use imgstow_application::ports::CatalogRepository;
    use std::path::Path;
    use std::sync::Arc;

    /// Selects the database of [`open`].
    pub const ENV: &str = "IMGSTOW_TEST_CATALOG";

    /// True when the tests run on PostgreSQL.
    pub fn on_postgres() -> bool {
        std::env::var(ENV).as_deref() == Ok("postgres")
    }

    const MARKER: &str = "postgres-test-database";

    /// Creates a new test database and remembers it in `dir`.
    async fn new_database(dir: &Path) -> sqlx::postgres::PgConnectOptions {
        let server = crate::postgres::testing::server()
            .unwrap_or_else(|| panic!("{ENV}=postgres needs {}", crate::postgres::testing::ENV));
        let admin = crate::postgres::options(&server).expect("the test server's connection string");
        let name = format!(
            "imgstow_test_{}",
            imgstow_domain::LibraryId::new().to_string().replace('-', "")
        );
        let options = crate::postgres::create_database(&admin, &name)
            .await
            .expect("create a test database");
        std::fs::write(dir.join(MARKER), &name).expect("remember the test database");
        options
    }

    /// Opens the test catalog that belongs to `dir`. On SQLite it is the file in
    /// `dir`; on PostgreSQL a database whose name is kept in `dir`, so that
    /// opening the same `dir` again (a restart) finds the same catalog.
    pub async fn open(dir: &Path) -> Arc<dyn CatalogRepository> {
        if !on_postgres() {
            return Arc::new(crate::SqliteCatalog::open(dir).await.expect("open the test catalog"));
        }
        std::fs::create_dir_all(dir).expect("create the test data directory");
        let options = match std::fs::read_to_string(dir.join(MARKER)) {
            Ok(name) => {
                let server = crate::postgres::testing::server().expect("the test server");
                crate::postgres::options(&server)
                    .expect("its connection string")
                    .database(name.trim())
            }
            Err(_) => new_database(dir).await,
        };
        Arc::new(
            crate::PostgresCatalog::connect_with(options)
                .await
                .expect("open the test catalog"),
        )
    }

    /// Puts the catalog of the backup folder `backup` in place as the test
    /// catalog of `dir` (a new installation), as `imgstow-server restore` would.
    pub async fn restore_backup(backup: &Path, dir: &Path) {
        std::fs::create_dir_all(dir).expect("create the test data directory");
        if on_postgres() {
            let options = new_database(dir).await;
            crate::postgres::dump::restore_into(
                options,
                None,
                &backup.join(imgstow_application::backup::PG_CATALOG_FILE),
            )
            .await
            .expect("restore the backup");
        } else {
            std::fs::copy(
                backup.join(imgstow_application::backup::CATALOG_FILE),
                dir.join(crate::CATALOG_FILE),
            )
            .expect("copy the backup's catalog");
        }
    }

    /// Runs one statement with text parameters (`$1`, `$2`, …) on the test
    /// catalog of `dir`, for tests that arrange a state no API offers (an
    /// expired link, a position).
    pub async fn execute(dir: &Path, sql: &'static str, params: &[&str]) {
        if on_postgres() {
            let name = std::fs::read_to_string(dir.join(MARKER)).expect("a test database");
            let server = crate::postgres::testing::server().expect("the test server");
            let options = crate::postgres::options(&server)
                .expect("its connection string")
                .database(name.trim());
            let pool = sqlx::PgPool::connect_with(options)
                .await
                .expect("connect to the test catalog");
            let mut query = sqlx::query(sql);
            for p in params {
                query = query.bind(*p);
            }
            query.execute(&pool).await.expect("run the statement");
            pool.close().await;
        } else {
            let path = dir.join(crate::CATALOG_FILE);
            let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", path.display()))
                .await
                .expect("open the test catalog file");
            let mut query = sqlx::query(sql);
            for p in params {
                query = query.bind(*p);
            }
            query.execute(&pool).await.expect("run the statement");
            pool.close().await;
        }
    }
}
