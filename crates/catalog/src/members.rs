//! Roles per library (IAM-01.3, ADR 0055).

use crate::convert::*;
use imgstow_application::access::{LibraryMember, LibraryRole, Resource};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{LibraryId, UserId};
use sqlx::sqlite::SqliteRow;
use sqlx::{Sqlite, SqlitePool, Transaction};
use time::OffsetDateTime;

fn role(row: &SqliteRow) -> AppResult<LibraryRole> {
    get_enum(row, "role", LibraryRole::parse)
}

pub async fn library_of(pool: &SqlitePool, resource: Resource) -> AppResult<Option<LibraryId>> {
    let (sql, id) = match resource {
        Resource::Library(id) => ("SELECT id FROM libraries WHERE id = ?1", id.to_string()),
        Resource::Asset(id) => ("SELECT library_id FROM assets WHERE id = ?1", id.to_string()),
        Resource::Album(id) => ("SELECT library_id FROM albums WHERE id = ?1", id.to_string()),
        Resource::SmartAlbum(id) => ("SELECT library_id FROM smart_albums WHERE id = ?1", id.to_string()),
        Resource::Job(id) => ("SELECT library_id FROM jobs WHERE id = ?1", id.to_string()),
        Resource::Import(id) => ("SELECT library_id FROM imports WHERE id = ?1", id.to_string()),
        Resource::Export(id) => ("SELECT library_id FROM exports WHERE id = ?1", id.to_string()),
        Resource::Transfer(id) => ("SELECT library_id FROM transfers WHERE id = ?1", id.to_string()),
        Resource::Root(id) => ("SELECT library_id FROM storage_roots WHERE id = ?1", id.to_string()),
        Resource::Variant(id) => (
            "SELECT a.library_id FROM edit_variants v JOIN assets a ON a.id = v.asset_id WHERE v.id = ?1",
            id.to_string(),
        ),
        Resource::ShareLink(id) => ("SELECT library_id FROM share_links WHERE id = ?1", id.to_string()),
        Resource::Upload(_) => {
            return Err(AppError::Internal("uploads are resolved by the application".into()));
        }
    };
    let value: Option<String> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    value
        .map(|v| v.parse().map_err(|_| corrupt("library_id", v)))
        .transpose()
}

pub async fn role_of(pool: &SqlitePool, library: LibraryId, user: UserId) -> AppResult<Option<LibraryRole>> {
    let row = sqlx::query("SELECT role FROM library_members WHERE library_id = ?1 AND user_id = ?2")
        .bind(library.to_string())
        .bind(user.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(role).transpose()
}

pub async fn libraries_of(pool: &SqlitePool, user: UserId) -> AppResult<Vec<(LibraryId, LibraryRole)>> {
    let rows = sqlx::query("SELECT library_id, role FROM library_members WHERE user_id = ?1")
        .bind(user.to_string())
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter().map(|r| Ok((get_id(r, "library_id")?, role(r)?))).collect()
}

pub async fn members(pool: &SqlitePool, library: LibraryId) -> AppResult<Vec<LibraryMember>> {
    let rows = sqlx::query(
        "SELECT m.user_id, m.role, m.added_at, u.username, u.display_name
         FROM library_members m JOIN users u ON u.id = m.user_id
         WHERE m.library_id = ?1 ORDER BY u.display_name, u.username_key",
    )
    .bind(library.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter()
        .map(|r| {
            Ok(LibraryMember {
                user_id: get_id(r, "user_id")?,
                username: get(r, "username")?,
                display_name: get(r, "display_name")?,
                role: role(r)?,
                added_at: parse_ts("added_at", &get::<String>(r, "added_at")?)?,
            })
        })
        .collect()
}

async fn keeps_an_admin(tx: &mut Transaction<'_, Sqlite>, library: LibraryId) -> AppResult<()> {
    let admins: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM library_members WHERE library_id = ?1 AND role = 'admin'")
            .bind(library.to_string())
            .fetch_one(&mut **tx)
            .await
            .map_err(db_err)?;
    if admins == 0 {
        return Err(AppError::Conflict("a library needs at least one administrator".into()));
    }
    Ok(())
}

pub async fn set(
    pool: &SqlitePool,
    library: LibraryId,
    user: UserId,
    role: LibraryRole,
    at: OffsetDateTime,
) -> AppResult<()> {
    let mut tx = write_tx(pool).await?;
    sqlx::query(
        "INSERT INTO library_members (library_id, user_id, role, added_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (library_id, user_id) DO UPDATE SET role = excluded.role",
    )
    .bind(library.to_string())
    .bind(user.to_string())
    .bind(role.as_str())
    .bind(ts(at))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    keeps_an_admin(&mut tx, library).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

pub async fn remove(pool: &SqlitePool, library: LibraryId, user: UserId) -> AppResult<bool> {
    let mut tx = write_tx(pool).await?;
    let removed = sqlx::query("DELETE FROM library_members WHERE library_id = ?1 AND user_id = ?2")
        .bind(library.to_string())
        .bind(user.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?
        .rows_affected();
    if removed == 0 {
        return Ok(false);
    }
    keeps_an_admin(&mut tx, library).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(true)
}

pub async fn adopt(pool: &SqlitePool, user: UserId, at: OffsetDateTime) -> AppResult<u64> {
    let mut tx = write_tx(pool).await?;
    let n = sqlx::query(
        "INSERT INTO library_members (library_id, user_id, role, added_at)
         SELECT id, ?1, 'admin', ?2 FROM libraries l
         WHERE NOT EXISTS (SELECT 1 FROM library_members m WHERE m.library_id = l.id)",
    )
    .bind(user.to_string())
    .bind(ts(at))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    tx.commit().await.map_err(db_err)?;
    Ok(n)
}
