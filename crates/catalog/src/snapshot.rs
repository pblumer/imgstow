//! Catalog snapshots for backups (OPS-01, ADR 0061): a consistent copy with
//! `VACUUM INTO`, and a summary of a snapshot file (schema version, rows per
//! table, integrity) that a restore compares with the backup's manifest.

use crate::convert::db_err;
use imgstow_application::backup::SnapshotSummary;
use imgstow_application::{AppError, AppResult};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, QueryBuilder, Row, Sqlite, SqliteConnection};
use std::collections::BTreeMap;
use std::path::Path;

/// Tables left out of the counts: sessions are not restored (ADR 0061).
const NOT_COUNTED: &[&str] = &["user_sessions", "_sqlx_migrations"];

/// Reads a snapshot file without changing it.
pub async fn summarize(path: &Path) -> AppResult<SnapshotSummary> {
    if !path.is_file() {
        return Err(AppError::NotFound(format!("{} is not a file", path.display())));
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(true)
        .pragma("trusted_schema", "OFF");
    let mut conn = SqliteConnection::connect_with(&options)
        .await
        .map_err(|e| AppError::InvalidInput(format!("{} is not a catalog: {e}", path.display())))?;
    let problems: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_all(&mut conn)
        .await
        .map_err(db_err)?
        .into_iter()
        .filter(|r: &String| r != "ok")
        .collect();
    let schema_version: Option<i64> = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations WHERE success = 1")
        .fetch_one(&mut conn)
        .await
        .map_err(|_| AppError::InvalidInput(format!("{} is not an imgstow catalog", path.display())))?;
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(db_err)?;
    let mut tables = BTreeMap::new();
    for name in names {
        if NOT_COUNTED.contains(&name.as_str()) {
            continue;
        }
        // The name comes from the schema itself, quoted as an identifier.
        let mut query = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM \"");
        query.push(name.replace('"', "\"\""));
        query.push("\"");
        let row = query.build().fetch_one(&mut conn).await.map_err(db_err)?;
        let count: i64 = row.try_get(0).map_err(db_err)?;
        tables.insert(name, u64::try_from(count).unwrap_or(0));
    }
    conn.close().await.map_err(db_err)?;
    Ok(SnapshotSummary {
        schema_version: schema_version.unwrap_or(0),
        tables,
        problems,
    })
}
