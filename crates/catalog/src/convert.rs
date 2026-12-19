//! Conversions between domain values and their column representation.

use imgstow_application::{AppError, AppResult};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use std::str::FromStr;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

pub fn db_err(err: sqlx::Error) -> AppError {
    if let sqlx::Error::Database(db) = &err {
        if db.is_unique_violation() {
            return AppError::Conflict("the record already exists".into());
        }
        if db.is_foreign_key_violation() {
            return AppError::NotFound("a referenced record does not exist".into());
        }
    }
    AppError::Internal(format!("catalog: {err}"))
}

pub fn corrupt(column: &str, value: impl std::fmt::Display) -> AppError {
    AppError::Internal(format!("catalog contains an invalid value in {column}: {value}"))
}

pub fn ts(value: OffsetDateTime) -> String {
    value
        .to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .expect("UTC timestamps within year 0..=9999 always format")
}

pub fn now() -> String {
    ts(OffsetDateTime::now_utc())
}

pub fn parse_ts(column: &str, value: &str) -> AppResult<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).map_err(|_| corrupt(column, value))
}

/// File modification times are stored as integer nanoseconds for exact equality.
pub fn mtime_ns(value: Option<OffsetDateTime>) -> Option<i64> {
    value.and_then(|v| i64::try_from(v.unix_timestamp_nanos()).ok())
}

pub fn mtime_from_ns(value: Option<i64>) -> AppResult<Option<OffsetDateTime>> {
    value
        .map(|ns| OffsetDateTime::from_unix_timestamp_nanos(i128::from(ns)).map_err(|_| corrupt("modified_at_ns", ns)))
        .transpose()
}

pub fn count(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub fn ucount(column: &str, value: i64) -> AppResult<u64> {
    u64::try_from(value).map_err(|_| corrupt(column, value))
}

pub fn get<'r, T>(row: &'r SqliteRow, column: &str) -> AppResult<T>
where
    T: sqlx::Decode<'r, sqlx::Sqlite> + sqlx::Type<sqlx::Sqlite>,
{
    row.try_get(column)
        .map_err(|e| AppError::Internal(format!("catalog column {column}: {e}")))
}

/// Reads a text column and parses it with `parse`.
pub fn get_enum<T>(row: &SqliteRow, column: &str, parse: impl Fn(&str) -> Option<T>) -> AppResult<T> {
    let raw: String = get(row, column)?;
    parse(&raw).ok_or_else(|| corrupt(column, raw))
}

pub fn get_id<T: FromStr>(row: &SqliteRow, column: &str) -> AppResult<T> {
    let raw: String = get(row, column)?;
    raw.parse().map_err(|_| corrupt(column, raw))
}

pub fn get_opt_id<T: FromStr>(row: &SqliteRow, column: &str) -> AppResult<Option<T>> {
    let raw: Option<String> = get(row, column)?;
    raw.map(|r| r.parse().map_err(|_| corrupt(column, r))).transpose()
}

pub fn get_u32(row: &SqliteRow, column: &str) -> AppResult<Option<u32>> {
    let raw: Option<i64> = get(row, column)?;
    raw.map(|v| u32::try_from(v).map_err(|_| corrupt(column, v)))
        .transpose()
}

pub fn get_u64(row: &SqliteRow, column: &str) -> AppResult<Option<u64>> {
    let raw: Option<i64> = get(row, column)?;
    raw.map(|v| ucount(column, v)).transpose()
}

/// Starts a write transaction. `BEGIN IMMEDIATE` takes the write lock at once:
/// a deferred transaction that reads first cannot upgrade once another
/// connection has written meanwhile (`SQLITE_BUSY_SNAPSHOT`, which the busy
/// timeout does not retry); an immediate one waits for the lock instead.
pub async fn write_tx(pool: &sqlx::SqlitePool) -> AppResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
    pool.begin_with("BEGIN IMMEDIATE").await.map_err(db_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtime_roundtrips_with_nanosecond_precision() {
        let t = OffsetDateTime::from_unix_timestamp_nanos(1_700_000_000_123_456_789).unwrap();
        assert_eq!(mtime_from_ns(mtime_ns(Some(t))).unwrap(), Some(t));
        assert_eq!(mtime_from_ns(None).unwrap(), None);
    }

    #[test]
    fn timestamps_are_utc_rfc3339() {
        let t = OffsetDateTime::from_unix_timestamp(0)
            .unwrap()
            .to_offset(time::macros::offset!(+2));
        assert_eq!(ts(t), "1970-01-01T00:00:00Z");
        assert_eq!(parse_ts("x", "1970-01-01T00:00:00Z").unwrap(), t);
    }
}
