//! The catalog on SQLite: one file in the data directory, locked against a
//! second process. The queries are shared with PostgreSQL (ADR 0063).

/// The larger of two values (SQL text, for `concat!`).
macro_rules! greatest {
    () => {
        "MAX"
    };
}

/// SQLite's unary plus: keeps the planner from using an index for the next term.
macro_rules! unindexed {
    () => {
        "+"
    };
}

/// The strings of a JSON array bound as text, as a one-column `SELECT`.
macro_rules! json_texts {
    ($param:literal) => {
        concat!("SELECT value FROM json_each(", $param, ")")
    };
}

/// The distinct asset ids of a group, comma-separated.
macro_rules! distinct_ids {
    () => {
        "GROUP_CONCAT(DISTINCT a.id)"
    };
}

/// A JSON array (as text) of an expression over the rows of a subquery; `[]`
/// when there are none.
macro_rules! json_array_agg {
    ($e:expr) => {
        concat!("json_group_array(", $e, ")")
    };
}

/// The function that builds a JSON object from key/value pairs.
macro_rules! json_object {
    () => {
        "json_object"
    };
}

#[path = "../shared/accounts.rs"]
mod accounts;
#[path = "../shared/albums.rs"]
mod albums;
#[path = "../shared/convert.rs"]
mod convert;
#[path = "../shared/duplicates.rs"]
mod duplicates;
#[path = "../shared/edits.rs"]
mod edits;
#[path = "../shared/exports.rs"]
mod exports;
mod fsguard;
#[path = "../shared/imports.rs"]
mod imports;
#[path = "../shared/integrity.rs"]
mod integrity;
#[path = "../shared/members.rs"]
mod members;
#[path = "../shared/offline.rs"]
mod offline;
#[path = "../shared/pairs.rs"]
mod pairs;
#[path = "../shared/presets.rs"]
mod presets;
#[path = "../shared/repo.rs"]
mod repo;
#[path = "../shared/share.rs"]
mod share;
#[path = "../shared/similar.rs"]
mod similar;
#[path = "../shared/smart.rs"]
mod smart;
mod snapshot;
#[path = "../shared/transfers.rs"]
mod transfers;
#[path = "../shared/trash.rs"]
mod trash;

/// The database of this instance of the shared queries.
type Db = sqlx::Sqlite;
type Pool = sqlx::SqlitePool;
type Conn = sqlx::SqliteConnection;
type DbRow = sqlx::sqlite::SqliteRow;
const DIALECT: crate::Dialect = crate::Dialect::Sqlite;

/// Starts a write transaction. `BEGIN IMMEDIATE` takes the write lock at once:
/// a deferred transaction that reads first cannot upgrade once another
/// connection has written meanwhile (`SQLITE_BUSY_SNAPSHOT`, which the busy
/// timeout does not retry); an immediate one waits for the lock instead.
pub(crate) async fn write_tx(pool: &Pool) -> AppResult<sqlx::Transaction<'static, Db>> {
    pool.begin_with("BEGIN IMMEDIATE").await.map_err(convert::db_err)
}

use imgstow_application::{AppError, AppResult};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/sqlite");

/// File name of the catalog database inside the data directory.
pub const CATALOG_FILE: &str = "catalog.sqlite3";

/// Lock file that keeps a second process away from the data directory.
pub const LOCK_FILE: &str = "imgstow.lock";

/// The catalog in a SQLite file (exported as `SqliteCatalog`).
#[derive(Clone)]
pub struct Catalog {
    pool: SqlitePool,
    /// Connection checkouts: one per statement outside a transaction, one per
    /// transaction (PERF-05 metrics).
    round_trips: Arc<std::sync::atomic::AtomicU64>,
    path: PathBuf,
    /// Exclusive OS lock on [`LOCK_FILE`], held until [`Catalog::close`]
    /// or until the process ends (the OS releases it even after a crash).
    lock: Arc<Mutex<Option<File>>>,
}

/// Takes the exclusive lock of the data directory. Another imgstow process
/// (or a second catalog in this process) would otherwise run recovery on jobs
/// that are still running and write to the same catalog and thumbnail cache.
pub(crate) fn lock_data_dir(data_dir: &Path) -> AppResult<File> {
    let path = data_dir.join(LOCK_FILE);
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| AppError::Internal(format!("cannot open lock file {}: {e}", path.display())))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(AppError::Conflict(format!(
                "another imgstow process is already using the data directory {}; close it first",
                data_dir.display()
            )));
        }
        Err(TryLockError::Error(e)) => {
            return Err(AppError::Internal(format!("cannot lock {}: {e}", path.display())));
        }
    }
    // For diagnostics only: which process holds the lock.
    let _ = file.set_len(0).and_then(|()| writeln!(file, "{}", std::process::id()));
    Ok(file)
}

impl Catalog {
    /// Opens (or creates) the catalog in `data_dir` and applies pending
    /// migrations. Refuses data directories on network file systems.
    pub async fn open(data_dir: &Path) -> AppResult<Self> {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| AppError::Internal(format!("cannot create data directory {}: {e}", data_dir.display())))?;
        let data_dir = dunce::canonicalize(data_dir)
            .map_err(|e| AppError::Internal(format!("cannot resolve data directory {}: {e}", data_dir.display())))?;
        if let Some(fs_type) = fsguard::remote_fs_type(&data_dir) {
            return Err(AppError::Unsupported(format!(
                "the data directory {} is on a network file system ({fs_type}); the catalog must be on a local disk",
                data_dir.display()
            )));
        }
        let lock = lock_data_dir(&data_dir)?;
        let path = data_dir.join(CATALOG_FILE);
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(10))
            .pragma("trusted_schema", "OFF");
        let round_trips = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let counter = round_trips.clone();
        let fresh = round_trips.clone();
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .before_acquire(move |_, _| {
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Box::pin(async { Ok(true) })
            })
            .after_connect(move |_, _| {
                fresh.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Box::pin(async { Ok(()) })
            })
            .connect_with(options)
            .await
            .map_err(|e| AppError::Internal(format!("cannot open catalog {}: {e}", path.display())))?;
        MIGRATOR
            .run(&pool)
            .await
            .map_err(|e| AppError::Internal(format!("catalog migration failed: {e}")))?;
        tracing::info!(path = %path.display(), "catalog opened");
        Ok(Self {
            pool,
            round_trips,
            path,
            lock: Arc::new(Mutex::new(Some(lock))),
        })
    }

    /// Location of the database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes a consistent snapshot of the catalog to `target`, which must not
    /// exist yet. Safe while the catalog is in use.
    pub async fn backup_to(&self, target: &Path) -> AppResult<()> {
        if target.exists() {
            return Err(AppError::Conflict(format!(
                "backup target {} already exists",
                target.display()
            )));
        }
        let target = target
            .to_str()
            .ok_or_else(|| AppError::InvalidInput("backup path is not valid UTF-8".into()))?;
        sqlx::query("VACUUM INTO ?1")
            .bind(target)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("catalog backup failed: {e}")))?;
        Ok(())
    }

    /// The newest schema version this build knows (its last migration).
    pub fn latest_schema_version() -> i64 {
        MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
    }

    /// Reads a snapshot file (a backup's catalog) without changing it.
    pub async fn summarize_snapshot(path: &Path) -> AppResult<imgstow_application::backup::SnapshotSummary> {
        snapshot::summarize(path).await
    }

    /// Ends every session: a restored catalog starts without signed-in
    /// people (ADR 0061).
    pub async fn end_all_sessions(&self) -> AppResult<u64> {
        let done = sqlx::query("DELETE FROM user_sessions")
            .execute(&self.pool)
            .await
            .map_err(convert::db_err)?;
        Ok(done.rows_affected())
    }

    /// SQLite's quick check: `["ok"]` when the database is sound.
    pub(crate) async fn quick_check(&self) -> AppResult<Vec<String>> {
        sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&self.pool)
            .await
            .map_err(convert::db_err)
    }

    /// Writes a snapshot to `target` and summarizes it (ADR 0061).
    pub(crate) async fn snapshot_to(&self, target: &Path) -> AppResult<imgstow_application::backup::SnapshotSummary> {
        self.backup_to(target).await?;
        snapshot::summarize(target).await
    }

    /// Runs SQLite's integrity check and returns its findings (empty if ok).
    pub async fn integrity_check(&self) -> AppResult<Vec<String>> {
        let rows: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_all(&self.pool)
            .await
            .map_err(convert::db_err)?;
        Ok(rows.into_iter().filter(|r| r != "ok").collect())
    }

    /// Closes all connections, checkpoints the write-ahead log and releases the
    /// data directory lock.
    pub async fn close(&self) {
        self.pool.close().await;
        if let Some(file) = self.lock.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = file.unlock();
        }
    }
}

impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteCatalog").field("path", &self.path).finish()
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;

    #[tokio::test]
    async fn collision_check_uses_the_collision_index() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path()).await.unwrap();
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "EXPLAIN QUERY PLAN {}",
            repo::COLLIDING_PATH
        )))
        .bind("root")
        .bind("key")
        .bind("path")
        .fetch_all(&catalog.pool)
        .await
        .unwrap();
        let detail = plan.iter().map(|row| row.3.as_str()).collect::<Vec<_>>().join("; ");
        assert!(
            detail.contains("asset_locations_collision (storage_root_id=? AND collision_key=?)"),
            "{detail}"
        );
    }

    /// The expression migration 0002 uses to backfill `parent_path`.
    #[tokio::test]
    async fn parent_path_backfill_expression() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path()).await.unwrap();
        let sql = include_str!("../../../../migrations/sqlite/0002_folders_and_metadata_version.sql");
        assert!(sql.contains("rtrim(rtrim(relative_path, replace(relative_path, '/', '')), '/')"));
        for (path, parent) in [
            ("a.jpg", ""),
            ("Noel/a.jpg", "Noel"),
            ("Noel/2024/b.c.jpg", "Noel/2024"),
            ("x y/ä ö/ß.png", "x y/ä ö"),
            ("aa/a", "aa"),
        ] {
            let got: String = sqlx::query_scalar("SELECT rtrim(rtrim(?1, replace(?1, '/', '')), '/')")
                .bind(path)
                .fetch_one(&catalog.pool)
                .await
                .unwrap();
            assert_eq!(got, parent, "{path}");
        }
    }

    /// Migration 0008 rebuilds `jobs` (new job kinds) on a catalog that already
    /// has jobs with issues, with foreign keys enforced as in production.
    #[tokio::test]
    async fn job_rebuild_keeps_jobs_and_their_issues() {
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        MIGRATOR.run_to(7, &pool).await.unwrap();
        for sql in [
            "INSERT INTO libraries (id, name, created_at) VALUES ('l', 'L', '2024-01-01T00:00:00Z')",
            "INSERT INTO jobs (id, kind, library_id, status, created_at) VALUES ('j1', 'scan', 'l', 'succeeded', '2024-01-01T00:00:00Z')",
            "INSERT INTO jobs (id, kind, library_id, status, created_at) VALUES ('j2', 'scan', 'l', 'failed', '2024-01-02T00:00:00Z')",
            "INSERT INTO job_issues (job_id, severity, item, message, created_at) VALUES ('j1', 'warning', 'a.jpg', 'm', '2024-01-01T00:00:00Z')",
            "INSERT INTO job_issues (job_id, severity, item, message, created_at) VALUES ('j2', 'error', 'b.jpg', 'm', '2024-01-02T00:00:00Z')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        MIGRATOR.run(&pool).await.unwrap();
        let counts: (i64, i64) =
            sqlx::query_as("SELECT (SELECT COUNT(*) FROM jobs), (SELECT COUNT(*) FROM job_issues)")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(counts, (2, 2));
        let broken: Vec<(String,)> = sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(broken.is_empty(), "{broken:?}");
        // New kinds are accepted; issues still need an existing job.
        sqlx::query("INSERT INTO jobs (id, kind, library_id, status, created_at) VALUES ('j3', 'import', 'l', 'running', '2024-01-03T00:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        let orphan = sqlx::query("INSERT INTO job_issues (job_id, severity, item, message, created_at) VALUES ('nope', 'error', 'x', 'm', 'x')")
            .execute(&pool)
            .await;
        assert!(orphan.is_err(), "the foreign key to jobs is kept");
        // Issue ids continue after the copied ones.
        sqlx::query("INSERT INTO job_issues (job_id, severity, item, message, created_at) VALUES ('j3', 'error', 'c.jpg', 'm', 'x')")
            .execute(&pool)
            .await
            .unwrap();
        let max: i64 = sqlx::query_scalar("SELECT MAX(id) FROM job_issues")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(max, 3);
    }
}
