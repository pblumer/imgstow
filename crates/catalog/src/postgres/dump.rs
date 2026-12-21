//! Backups of a catalog on PostgreSQL (ADR 0061, ADR 0063): `pg_dump` in the
//! custom format from an exported snapshot, so that the dump and the row counts
//! of the manifest describe the same state; restored with `pg_restore` in one
//! transaction into an empty database.
//!
//! The client programs get the connection through `PG*` environment variables,
//! never on their command line, where other local users could read a password.

use super::{Catalog, Pool, convert::db_err};
use imgstow_application::backup::SnapshotSummary;
use imgstow_application::s3::Secret;
use imgstow_application::{AppError, AppResult};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Directory of `pg_dump` and `pg_restore` when they are not on `PATH`.
pub const PG_BIN_ENV: &str = "IMGSTOW_PG_BIN";

/// Tables a backup does not count: the migration journal and the sessions,
/// which are not part of a backup (ADR 0061).
const NOT_COUNTED: [&str; 2] = ["_sqlx_migrations", "user_sessions"];

/// How the client programs reach the catalog database.
#[derive(Clone)]
pub(crate) struct Access {
    pub(crate) options: PgConnectOptions,
    pub(crate) password: Option<Secret>,
}

impl Access {
    /// The password of a connection string (`postgres://user:password@…` or
    /// `?password=…`), kept apart because the options do not give it back.
    pub(crate) fn password_of(url: &str) -> Option<Secret> {
        let parsed = url::Url::parse(url).ok()?;
        if let Some(password) = parsed.password() {
            let decoded = url::form_urlencoded::parse(format!("p={password}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())?;
            return Some(Secret::new(decoded));
        }
        parsed
            .query_pairs()
            .find(|(k, _)| k == "password")
            .map(|(_, v)| Secret::new(v.into_owned()))
    }

    fn command(&self, program: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(tool(program));
        let o = &self.options;
        match o.get_socket() {
            Some(socket) => command.env("PGHOST", socket),
            None => command.env("PGHOST", o.get_host()),
        };
        command
            .env("PGPORT", o.get_port().to_string())
            .env("PGUSER", o.get_username())
            .env("PGAPPNAME", "imgstow")
            .env("PGSSLMODE", ssl_mode(o.get_ssl_mode()))
            .env_remove("PGPASSFILE")
            .env_remove("PGSERVICE");
        match &self.password {
            Some(password) => command.env("PGPASSWORD", password.expose()),
            None => command.env_remove("PGPASSWORD"),
        };
        if let Some(database) = o.get_database() {
            command.env("PGDATABASE", database);
        }
        command.kill_on_drop(true);
        command
    }
}

fn ssl_mode(mode: PgSslMode) -> &'static str {
    match mode {
        PgSslMode::Disable => "disable",
        PgSslMode::Allow => "allow",
        PgSslMode::Prefer => "prefer",
        PgSslMode::Require => "require",
        PgSslMode::VerifyCa => "verify-ca",
        PgSslMode::VerifyFull => "verify-full",
    }
}

/// A PostgreSQL client program, from [`PG_BIN_ENV`] or `PATH`.
fn tool(name: &str) -> PathBuf {
    match std::env::var_os(PG_BIN_ENV) {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(name),
        _ => PathBuf::from(name),
    }
}

/// Runs a client program and turns a failure into a plain error (its standard
/// error names hosts and tables, never the password).
async fn run(mut command: tokio::process::Command, what: &str) -> AppResult<Vec<u8>> {
    let output = command.output().await.map_err(|e| {
        AppError::Unsupported(format!(
            "{what} needs the PostgreSQL client programs (pg_dump, pg_restore) on PATH or in {PG_BIN_ENV}: {e}"
        ))
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).take(5).collect();
        return Err(AppError::Internal(format!("{what} failed: {}", detail.join("; "))));
    }
    Ok(output.stdout)
}

/// Rows per table of the catalog (without the tables in [`NOT_COUNTED`]).
async fn table_rows(conn: &mut sqlx::PgConnection) -> AppResult<BTreeMap<String, u64>> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT tablename::text FROM pg_tables WHERE schemaname = current_schema() ORDER BY tablename",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut tables = BTreeMap::new();
    for name in names {
        if NOT_COUNTED.contains(&name.as_str()) {
            continue;
        }
        if !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(AppError::Internal(format!(
                "unexpected table name {name:?} in the catalog"
            )));
        }
        // The name is checked above; identifiers cannot be bound.
        let rows: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM \"{name}\"")))
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
        tables.insert(name, u64::try_from(rows).unwrap_or(0));
    }
    Ok(tables)
}

async fn schema_version(conn: &mut sqlx::PgConnection) -> AppResult<i64> {
    sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success")
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)
}

impl Catalog {
    /// Dumps the catalog into `target` (which must not exist) and summarizes
    /// the same snapshot.
    pub(crate) async fn snapshot_to(&self, target: &Path) -> AppResult<SnapshotSummary> {
        if target.exists() {
            return Err(AppError::Conflict(format!(
                "backup target {} already exists",
                target.display()
            )));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await
            .map_err(db_err)?;
        let snapshot: String = sqlx::query_scalar("SELECT pg_export_snapshot()")
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let schema_version = schema_version(&mut tx).await?;
        let tables = table_rows(&mut tx).await?;
        let mut command = self.access.command("pg_dump");
        command
            .arg("--format=custom")
            .arg("--no-owner")
            .arg("--no-privileges")
            .arg(format!("--snapshot={snapshot}"))
            .arg("--exclude-table-data=user_sessions")
            .arg("--file")
            .arg(target);
        let done = run(command, "the backup with pg_dump").await;
        tx.commit().await.map_err(db_err)?;
        if let Err(err) = done {
            let _ = std::fs::remove_file(target);
            return Err(err);
        }
        Ok(SnapshotSummary {
            schema_version,
            tables,
            problems: Vec::new(),
        })
    }
}

/// Major version of a client program (`pg_restore (PostgreSQL) 18.1` gives 18).
async fn client_major(program: &str) -> AppResult<i32> {
    let mut command = tokio::process::Command::new(tool(program));
    command.arg("--version").kill_on_drop(true);
    let out = run(command, &format!("{program} --version")).await?;
    parse_major(&String::from_utf8_lossy(&out))
        .ok_or_else(|| AppError::Internal(format!("{program} reports no version it can be checked by")))
}

fn parse_major(version: &str) -> Option<i32> {
    let word = version
        .split_whitespace()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    word.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// Checks that `dump` is a readable archive of `pg_dump` (its table of contents).
pub async fn check_dump(dump: &Path) -> AppResult<()> {
    let mut command = tokio::process::Command::new(tool("pg_restore"));
    command.arg("--list").arg(dump).kill_on_drop(true);
    run(command, "reading the backup with pg_restore").await.map(|_| ())
}

/// Restores `dump` into the database of `url`, which must be empty and sort
/// by bytes, in one transaction: on failure the database stays empty.
pub async fn restore_dump(url: &str, dump: &Path) -> AppResult<()> {
    restore_into(super::options(url)?, Access::password_of(url), dump).await
}

/// [`restore_dump`] with prepared options.
pub(crate) async fn restore_into(options: PgConnectOptions, password: Option<Secret>, dump: &Path) -> AppResult<()> {
    let database = options.get_database().unwrap_or("(default)").to_owned();
    let pool: Pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.clone())
        .await
        .map_err(|e| AppError::Internal(format!("cannot connect to {database}: {}", super::safe(&e))))?;
    let checks: (i64, String, i32) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM pg_tables WHERE schemaname = current_schema()),
                (SELECT datcollate::text FROM pg_database WHERE datname = current_database()),
                current_setting('server_version_num')::int / 10000",
    )
    .fetch_one(&pool)
    .await
    .map_err(db_err)?;
    pool.close().await;
    if checks.0 > 0 {
        return Err(AppError::Conflict(format!(
            "the database {database} is not empty; restore into a new, empty database"
        )));
    }
    if !super::byte_order(&checks.1) {
        return Err(AppError::Unsupported(format!(
            "the database {database} sorts text by {}; create it with LC_COLLATE 'C'",
            checks.1
        )));
    }
    // PostgreSQL restores an archive only into a server at least as new as
    // pg_restore: a newer one writes settings an older server does not know,
    // and would fail halfway through.
    let client = client_major("pg_restore").await?;
    if client > checks.2 {
        return Err(AppError::Unsupported(format!(
            "pg_restore {client} is newer than the database server ({}); use the PostgreSQL {} client programs (on PATH or in {PG_BIN_ENV})",
            checks.2, checks.2
        )));
    }
    let access = Access { options, password };
    let mut command = access.command("pg_restore");
    command
        .arg("--single-transaction")
        .arg("--exit-on-error")
        .arg("--no-owner")
        .arg("--no-privileges")
        .arg(format!("--dbname={database}"))
        .arg(dump);
    run(command, "the restore with pg_restore").await.map(|_| ())
}

/// Schema version and rows per table of an open catalog, as a backup
/// manifest counts them.
pub async fn summarize(catalog: &Catalog) -> AppResult<SnapshotSummary> {
    let mut conn = catalog.pool.acquire().await.map_err(db_err)?;
    Ok(SnapshotSummary {
        schema_version: schema_version(&mut conn).await?,
        tables: table_rows(&mut conn).await?,
        problems: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::Access;

    #[test]
    fn client_versions_are_read() {
        assert_eq!(super::parse_major("pg_restore (PostgreSQL) 18.1\n"), Some(18));
        assert_eq!(
            super::parse_major("pg_restore (PostgreSQL) 16.6 (Ubuntu 16.6-0ubuntu0.24.04.1)"),
            Some(16)
        );
        assert_eq!(super::parse_major("pg_restore (PostgreSQL) 19devel"), Some(19));
        assert_eq!(super::parse_major("nothing"), None);
    }

    #[test]
    fn passwords_come_from_the_address_decoded() {
        let p = Access::password_of("postgres://anna:s%40cret%2Fx@db:5432/photos").unwrap();
        assert_eq!(p.expose(), "s@cret/x");
        let q = Access::password_of("postgres://anna@db/photos?password=abc&sslmode=require").unwrap();
        assert_eq!(q.expose(), "abc");
        assert!(Access::password_of("postgres://anna@db/photos").is_none());
    }
}
