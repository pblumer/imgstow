//! Server accounts and sessions (IAM-01.2, ADR 0054). Only hashes are kept:
//! Argon2id for passwords, SHA-256 for session tokens.

use crate::convert::*;
use imgstow_application::accounts::{NewUserRecord, SessionRecord, User, UserRecord, UserUpdate};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{SessionId, UserId};
use sqlx::sqlite::SqliteRow;
use sqlx::{Sqlite, SqlitePool, Transaction};
use time::OffsetDateTime;

fn user_from_row(row: &SqliteRow) -> AppResult<UserRecord> {
    let disabled: Option<String> = get(row, "disabled_at")?;
    Ok(UserRecord {
        user: User {
            id: get_id(row, "id")?,
            username: get(row, "username")?,
            display_name: get(row, "display_name")?,
            is_admin: get::<i64>(row, "is_admin")? != 0,
            disabled: disabled.is_some(),
            created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
            revision: ucount("revision", get(row, "revision")?)?,
        },
        password_hash: get(row, "password_hash")?,
        password_changed_at: parse_ts("password_changed_at", &get::<String>(row, "password_changed_at")?)?,
    })
}

fn session_from_row(row: &SqliteRow) -> AppResult<SessionRecord> {
    Ok(SessionRecord {
        id: get_id(row, "session_id")?,
        user_id: get_id(row, "user_id")?,
        created_at: parse_ts("created_at", &get::<String>(row, "session_created_at")?)?,
        last_seen_at: parse_ts("last_seen_at", &get::<String>(row, "last_seen_at")?)?,
        expires_at: parse_ts("expires_at", &get::<String>(row, "expires_at")?)?,
        client: get(row, "client")?,
    })
}

async fn fetch(tx: &mut Transaction<'_, Sqlite>, id: UserId) -> AppResult<UserRecord> {
    let row = sqlx::query("SELECT * FROM users WHERE id = ?1")
        .bind(id.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("account {id}")))?;
    user_from_row(&row)
}

pub async fn count(pool: &SqlitePool) -> AppResult<u64> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await
        .map_err(db_err)?;
    ucount("users", n)
}

pub async fn create(pool: &SqlitePool, user: &NewUserRecord, first: bool) -> AppResult<User> {
    let mut tx = write_tx(pool).await?;
    if first {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        if n > 0 {
            return Err(AppError::Conflict("the server is set up already".into()));
        }
    }
    let created = ts(user.created_at);
    sqlx::query(
        "INSERT INTO users (id, username, username_key, display_name, password_hash, is_admin, created_at,
                            password_changed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
    )
    .bind(user.id.to_string())
    .bind(&user.username)
    .bind(imgstow_application::accounts::username_key(&user.username))
    .bind(&user.display_name)
    .bind(&user.password_hash)
    .bind(i64::from(user.is_admin))
    .bind(&created)
    .execute(&mut *tx)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AppError::Conflict("an account with this user name exists already".into())
        }
        _ => db_err(err),
    })?;
    let record = fetch(&mut tx, user.id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(record.user)
}

pub async fn by_name(pool: &SqlitePool, key: &str) -> AppResult<Option<UserRecord>> {
    let row = sqlx::query("SELECT * FROM users WHERE username_key = ?1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(user_from_row).transpose()
}

pub async fn by_id(pool: &SqlitePool, id: UserId) -> AppResult<Option<UserRecord>> {
    let row = sqlx::query("SELECT * FROM users WHERE id = ?1")
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(user_from_row).transpose()
}

pub async fn list(pool: &SqlitePool) -> AppResult<Vec<User>> {
    let rows = sqlx::query("SELECT * FROM users ORDER BY username_key")
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter().map(|r| user_from_row(r).map(|u| u.user)).collect()
}

pub async fn update(pool: &SqlitePool, id: UserId, revision: u64, update: &UserUpdate) -> AppResult<User> {
    let mut tx = write_tx(pool).await?;
    let old = fetch(&mut tx, id).await?;
    if old.user.revision != revision {
        return Err(AppError::Conflict(
            "the account was changed elsewhere in the meantime; reload and try again".into(),
        ));
    }
    let display_name = update.display_name.as_deref().unwrap_or(&old.user.display_name);
    let is_admin = update.is_admin.unwrap_or(old.user.is_admin);
    let disabled_at: Option<String> = match update.disabled_at {
        Some(Some(at)) if !old.user.disabled => Some(ts(at)),
        Some(Some(_)) => sqlx::query_scalar("SELECT disabled_at FROM users WHERE id = ?1")
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?,
        Some(None) => None,
        None => sqlx::query_scalar("SELECT disabled_at FROM users WHERE id = ?1")
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?,
    };
    sqlx::query(
        "UPDATE users SET display_name = ?2, is_admin = ?3, disabled_at = ?4, revision = revision + 1
         WHERE id = ?1",
    )
    .bind(id.to_string())
    .bind(display_name)
    .bind(i64::from(is_admin))
    .bind(&disabled_at)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    let admins: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE is_admin = 1 AND disabled_at IS NULL")
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
    if admins == 0 {
        return Err(AppError::Conflict(
            "the server needs at least one enabled administrator".into(),
        ));
    }
    if disabled_at.is_some() {
        sqlx::query("DELETE FROM user_sessions WHERE user_id = ?1")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    let record = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(record.user)
}

pub async fn set_password(pool: &SqlitePool, id: UserId, hash: &str, keep: Option<SessionId>) -> AppResult<()> {
    let mut tx = write_tx(pool).await?;
    let changed = sqlx::query("UPDATE users SET password_hash = ?2, password_changed_at = ?3 WHERE id = ?1")
        .bind(id.to_string())
        .bind(hash)
        .bind(now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?
        .rows_affected();
    if changed == 0 {
        return Err(AppError::NotFound(format!("account {id}")));
    }
    delete_of(&mut tx, id, keep).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

async fn delete_of(tx: &mut Transaction<'_, Sqlite>, user: UserId, keep: Option<SessionId>) -> AppResult<u64> {
    let keep = keep.map(|k| k.to_string()).unwrap_or_default();
    Ok(sqlx::query("DELETE FROM user_sessions WHERE user_id = ?1 AND id <> ?2")
        .bind(user.to_string())
        .bind(keep)
        .execute(&mut **tx)
        .await
        .map_err(db_err)?
        .rows_affected())
}

pub async fn delete_sessions_of(pool: &SqlitePool, user: UserId, keep: Option<SessionId>) -> AppResult<u64> {
    let mut tx = write_tx(pool).await?;
    let n = delete_of(&mut tx, user, keep).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(n)
}

pub async fn create_session(
    pool: &SqlitePool,
    session: &SessionRecord,
    token_hash: &str,
    max_per_user: usize,
) -> AppResult<()> {
    let mut tx = write_tx(pool).await?;
    sqlx::query(
        "INSERT INTO user_sessions (id, user_id, token_hash, created_at, last_seen_at, expires_at, client)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(session.id.to_string())
    .bind(session.user_id.to_string())
    .bind(token_hash)
    .bind(ts(session.created_at))
    .bind(ts(session.last_seen_at))
    .bind(ts(session.expires_at))
    .bind(&session.client)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    // Session ids are UUIDv7: ordered by creation.
    sqlx::query(
        "DELETE FROM user_sessions WHERE user_id = ?1 AND id NOT IN
           (SELECT id FROM user_sessions WHERE user_id = ?1 ORDER BY id DESC LIMIT ?2)",
    )
    .bind(session.user_id.to_string())
    .bind(i64::try_from(max_per_user).unwrap_or(i64::MAX))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

pub async fn session_by_token(pool: &SqlitePool, token_hash: &str) -> AppResult<Option<(SessionRecord, UserRecord)>> {
    let row = sqlx::query(
        "SELECT u.*, s.id AS session_id, s.user_id, s.created_at AS session_created_at, s.last_seen_at, s.expires_at, s.client
         FROM user_sessions s JOIN users u ON u.id = s.user_id WHERE s.token_hash = ?1",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    row.as_ref()
        .map(|r| Ok((session_from_row(r)?, user_from_row(r)?)))
        .transpose()
}

pub async fn touch_session(pool: &SqlitePool, id: SessionId, at: OffsetDateTime) -> AppResult<()> {
    sqlx::query("UPDATE user_sessions SET last_seen_at = ?2 WHERE id = ?1")
        .bind(id.to_string())
        .bind(ts(at))
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn delete_session(pool: &SqlitePool, id: SessionId) -> AppResult<()> {
    sqlx::query("DELETE FROM user_sessions WHERE id = ?1")
        .bind(id.to_string())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn list_sessions(pool: &SqlitePool, user: UserId) -> AppResult<Vec<SessionRecord>> {
    let rows = sqlx::query(
        "SELECT s.id AS session_id, s.user_id, s.created_at AS session_created_at, s.last_seen_at, s.expires_at, s.client
         FROM user_sessions s WHERE s.user_id = ?1 ORDER BY s.id DESC",
    )
    .bind(user.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(session_from_row).collect()
}
