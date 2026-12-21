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
