//! The catalog on PostgreSQL (ADR 0063): the queries of `src/shared` with
//! PostgreSQL types, its own migrations (`migrations/postgres`) and a lock
//! that keeps write transactions in a row, as SQLite does.

/// The larger of two values (SQL text, for `concat!`).
macro_rules! greatest {
    () => {
        "GREATEST"
    };
}

/// Nothing: SQLite's unary plus (no index for the next term) has no use here.
macro_rules! unindexed {
    () => {
        ""
    };
}

/// The strings of a JSON array bound as text, as a one-column `SELECT`.
macro_rules! json_texts {
    ($param:literal) => {
        concat!("SELECT jsonb_array_elements_text(CAST(", $param, " AS jsonb))")
    };
}

/// The distinct asset ids of a group, comma-separated.
macro_rules! distinct_ids {
    () => {
        "string_agg(DISTINCT a.id, ',')"
    };
}

/// A JSON array (as text) of an expression over the rows of a subquery; `[]`
/// when there are none.
macro_rules! json_array_agg {
    ($e:expr) => {
        concat!("COALESCE(CAST(json_agg(", $e, ") AS TEXT), '[]')")
    };
}

/// The function that builds a JSON object from key/value pairs.
macro_rules! json_object {
    () => {
        "json_build_object"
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
#[path = "../shared/transfers.rs"]
mod transfers;
#[path = "../shared/trash.rs"]
mod trash;

/// The database of this instance of the shared queries.
type Db = sqlx::Postgres;
type Pool = sqlx::PgPool;
type Conn = sqlx::PgConnection;
type DbRow = sqlx::postgres::PgRow;
const DIALECT: crate::Dialect = crate::Dialect::Postgres;

pub(crate) mod dump;
pub use dump::{PG_BIN_ENV, check_dump, restore_dump, summarize};
pub use sqlx::postgres::PgConnectOptions;

use imgstow_application::{AppError, AppResult};
use sqlx::postgres::PgPoolOptions;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub(crate) static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/postgres");

/// Key of the transaction-level advisory lock that every write transaction
/// takes first: one writer at a time per catalog, as with SQLite, so the
/// shared read-then-write transactions keep their meaning.
const WRITE_LOCK: i64 = 0x696d_6773_746f_7701;

/// Starts a write transaction: waits for the catalog's write lock, which
/// PostgreSQL releases at commit or rollback.
pub(crate) async fn write_tx(pool: &Pool) -> AppResult<sqlx::Transaction<'static, Db>> {
    let mut tx = pool.begin().await.map_err(convert::db_err)?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(WRITE_LOCK)
        .execute(&mut *tx)
        .await
        .map_err(convert::db_err)?;
    Ok(tx)
}

/// The catalog in a PostgreSQL database (exported as `PostgresCatalog`).
#[derive(Clone)]
pub struct Catalog {
    pool: Pool,
    /// Connection checkouts: one per statement outside a transaction, one per
    /// transaction (PERF-05 metrics).
    round_trips: Arc<AtomicU64>,
    /// Database name, for logs and errors (never the connection string).
    database: String,
    /// How `pg_dump` reaches the database.
    access: Arc<dump::Access>,
    /// With [`Catalog::open`]: the connection that holds the catalog's
    /// session lock, and the lock of the data directory.
    owner: Arc<tokio::sync::Mutex<Option<sqlx::PgConnection>>>,
    lock: Arc<std::sync::Mutex<Option<std::fs::File>>>,
}

/// Key of the session-level advisory lock that one server holds while it
/// uses the catalog: a second server (another data directory) would run
/// recovery on jobs that are still running.
const OWNER_LOCK: i64 = 0x696d_6773_746f_7702;

impl Catalog {
    /// Connects to the catalog database named by `url`
    /// (`postgres://user:password@host:port/database`) and applies pending
    /// migrations. The database must sort text by bytes (collation `C`).
    ///
    /// The connection string may hold a password: it is never logged and never
    /// part of an error.
    pub async fn connect(url: &str) -> AppResult<Self> {
        let mut catalog = Self::connect_with(options(url)?).await?;
        catalog.access = Arc::new(dump::Access {
            options: catalog.access.options.clone(),
            password: dump::Access::password_of(url),
        });
        Ok(catalog)
    }

    /// Opens the catalog of a server: connects as [`Catalog::connect`] does,
    /// then takes the catalog's session lock and the lock of `data_dir` (the
    /// thumbnail cache and S3 credentials), so that one server at a time uses
    /// either.
    pub async fn open(url: &str, data_dir: &std::path::Path) -> AppResult<Self> {
        Self::open_with(options(url)?, dump::Access::password_of(url), data_dir).await
    }

    /// [`Catalog::open`] with prepared options and the password they carry
    /// (for `pg_dump`, which cannot read it from the options).
    pub async fn open_with(
        options: PgConnectOptions,
        password: Option<imgstow_application::s3::Secret>,
        data_dir: &std::path::Path,
    ) -> AppResult<Self> {
        let file = crate::sqlite::lock_data_dir(data_dir)?;
        let mut catalog = Self::connect_with(options).await?;
        catalog.access = Arc::new(dump::Access {
            options: catalog.access.options.clone(),
            password,
        });
        let mut conn = <sqlx::PgConnection as sqlx::Connection>::connect_with(&catalog.access.options)
            .await
            .map_err(|e| AppError::Internal(format!("cannot connect to the catalog database: {}", safe(&e))))?;
        let owned: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(OWNER_LOCK)
            .fetch_one(&mut conn)
            .await
            .map_err(convert::db_err)?;
        if !owned {
            catalog.pool.close().await;
            return Err(AppError::Conflict(format!(
                "another imgstow server is using the catalog database {}; stop it first",
                catalog.database
            )));
        }
        *catalog.owner.lock().await = Some(conn);
        *catalog.lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
        Ok(catalog)
    }

    /// Connects with prepared options, see [`Catalog::connect`].
    pub async fn connect_with(options: PgConnectOptions) -> AppResult<Self> {
        let options = options.application_name("imgstow");
        let access = Arc::new(dump::Access {
            options: options.clone(),
            password: None,
        });
        let database = options.get_database().unwrap_or("(default)").to_owned();
        let round_trips = Arc::new(AtomicU64::new(0));
        let counter = round_trips.clone();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(30))
            .before_acquire(move |_, _| {
                counter.fetch_add(1, Ordering::Relaxed);
                Box::pin(async { Ok(true) })
            })
            .connect_with(options)
            .await
            .map_err(|e| {
                AppError::Internal(format!(
                    "cannot connect to the catalog database {database}: {}",
                    safe(&e)
                ))
            })?;
        let collation: String =
            sqlx::query_scalar("SELECT datcollate::text FROM pg_database WHERE datname = current_database()")
                .fetch_one(&pool)
                .await
                .map_err(convert::db_err)?;
        if !byte_order(&collation) {
            pool.close().await;
            return Err(AppError::Unsupported(format!(
                "the catalog database {database} sorts text by {collation}; create it with LC_COLLATE 'C'"
            )));
        }
        MIGRATOR
            .run(&pool)
            .await
            .map_err(|e| AppError::Internal(format!("catalog migration failed: {}", safe_migrate(&e))))?;
        tracing::info!(database = %database, "catalog opened");
        Ok(Self {
            pool,
            round_trips,
            database,
            access,
            owner: Arc::new(tokio::sync::Mutex::new(None)),
            lock: Arc::new(std::sync::Mutex::new(None)),
        })
    }

    /// The newest schema version this build knows (its last migration).
    pub fn latest_schema_version() -> i64 {
        MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
    }

    /// The database is reachable: `["ok"]`.
    pub(crate) async fn quick_check(&self) -> AppResult<Vec<String>> {
        sqlx::query_scalar("SELECT 'ok'")
            .fetch_all(&self.pool)
            .await
            .map_err(convert::db_err)
    }

    /// Ends every session: a restored catalog starts without signed-in people.
    pub async fn end_all_sessions(&self) -> AppResult<u64> {
        let done = sqlx::query("DELETE FROM user_sessions")
            .execute(&self.pool)
            .await
            .map_err(convert::db_err)?;
        Ok(done.rows_affected())
    }

    /// Closes all connections and releases the catalog's session lock and the
    /// data directory.
    pub async fn close(&self) {
        self.pool.close().await;
        if let Some(conn) = self.owner.lock().await.take() {
            let _ = sqlx::Connection::close(conn).await;
        }
        if let Some(file) = self.lock.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = file.unlock();
        }
    }
}

impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresCatalog")
            .field("database", &self.database)
            .finish()
    }
}

/// True for collations that sort text by bytes (or code points), as SQLite does.
fn byte_order(collation: &str) -> bool {
    matches!(collation, "C" | "POSIX" | "C.UTF-8" | "C.utf8" | "ucs_basic")
}

/// Parses a connection string without echoing it in the error.
pub fn options(url: &str) -> AppResult<PgConnectOptions> {
    PgConnectOptions::from_str(url)
        .map_err(|_| AppError::InvalidInput("the PostgreSQL connection string is not valid".into()))
}

/// Creates an empty catalog database `name` (letters, digits and `_`) that
/// sorts text by bytes, using a role that may create databases, and returns the
/// options to reach it with the same role.
pub async fn create_database(admin: &PgConnectOptions, name: &str) -> AppResult<PgConnectOptions> {
    let valid = !name.is_empty()
        && name.len() <= 63
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !name.as_bytes()[0].is_ascii_digit();
    if !valid {
        return Err(AppError::InvalidInput(format!("{name:?} is not a valid database name")));
    }
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin.clone())
        .await
        .map_err(|e| AppError::Internal(format!("cannot connect to PostgreSQL: {}", safe(&e))))?;
    // The name is checked above; identifiers cannot be bound.
    let sql = format!("CREATE DATABASE {name} TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'");
    let done = sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await;
    pool.close().await;
    done.map_err(convert::db_err)?;
    Ok(admin.clone().database(name))
}

/// A database error as an application error (for the operator registry).
pub(crate) fn db_error(err: sqlx::Error) -> AppError {
    convert::db_err(err)
}

/// A connection error without anything of the connection string.
pub(crate) fn safe(err: &sqlx::Error) -> String {
    match err {
        sqlx::Error::Database(db) => db.message().to_owned(),
        sqlx::Error::Io(io) => io.to_string(),
        sqlx::Error::Tls(_) => "TLS failed".into(),
        sqlx::Error::PoolTimedOut => "timed out".into(),
        _ => "the connection failed".into(),
    }
}

fn safe_migrate(err: &sqlx::migrate::MigrateError) -> String {
    match err {
        sqlx::migrate::MigrateError::Execute(e) | sqlx::migrate::MigrateError::ExecuteMigration(e, _) => safe(e),
        other => other.to_string(),
    }
}

/// Support for tests against PostgreSQL (this crate's and others').
pub mod testing {
    use super::Catalog;
    use std::sync::Once;

    /// Connection string of a role that may create databases on a throw-away
    /// server, e.g. from `scripts/with-postgres.sh`.
    pub const ENV: &str = "IMGSTOW_TEST_POSTGRES";
    /// Set to `1` to fail instead of skipping when [`ENV`] is missing (CI).
    pub const REQUIRE_ENV: &str = "IMGSTOW_REQUIRE_POSTGRES";

    /// The test server's connection string, or `None` (with a note, once) when
    /// tests against PostgreSQL are to be skipped.
    pub fn server() -> Option<String> {
        static NOTE: Once = Once::new();
        match std::env::var(ENV) {
            Ok(url) if !url.is_empty() => Some(url),
            _ => {
                assert!(
                    std::env::var(REQUIRE_ENV).as_deref() != Ok("1"),
                    "{REQUIRE_ENV}=1 but {ENV} is not set"
                );
                NOTE.call_once(|| {
                    eprintln!("PostgreSQL tests skipped: {ENV} is not set (see scripts/with-postgres.sh)")
                });
                None
            }
        }
    }

    /// A catalog in a new, empty database of the test server, or `None` when
    /// there is none. The databases are left to the throw-away server.
    pub async fn fresh_catalog() -> Option<Catalog> {
        let admin = super::options(&server()?).expect("the test server's connection string");
        let name = format!(
            "imgstow_test_{}",
            imgstow_domain::LibraryId::new().to_string().replace('-', "")
        );
        let options = super::create_database(&admin, &name)
            .await
            .expect("create a test database");
        Some(Catalog::connect_with(options).await.expect("open the test catalog"))
    }
}
