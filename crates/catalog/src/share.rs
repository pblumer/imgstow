//! Share links (IAM-01.4, ADR 0057). Only token hashes are stored.

use crate::convert::*;
use imgstow_application::AppResult;
use imgstow_application::share::ShareLink;
use imgstow_domain::{AlbumId, LibraryId, ShareLinkId};
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteRow;
use time::OffsetDateTime;

macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, album_id, library_id, created_by, created_at, expires_at, revoked_at,
                allow_download, show_location, last_used_at FROM share_links ",
            $rest
        )
    };
}

fn link(row: &SqliteRow) -> AppResult<ShareLink> {
    let time = |column: &str| -> AppResult<Option<OffsetDateTime>> {
        get::<Option<String>>(row, column)?
            .map(|v| parse_ts(column, &v))
            .transpose()
    };
    Ok(ShareLink {
        id: get_id(row, "id")?,
        album_id: get_id(row, "album_id")?,
        library_id: get_id(row, "library_id")?,
        created_by: get_opt_id(row, "created_by")?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        expires_at: parse_ts("expires_at", &get::<String>(row, "expires_at")?)?,
        revoked_at: time("revoked_at")?,
        allow_download: get(row, "allow_download")?,
        show_location: get(row, "show_location")?,
        last_used_at: time("last_used_at")?,
    })
}

pub async fn insert(pool: &SqlitePool, link: &ShareLink, token_hash: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO share_links (id, album_id, library_id, token_hash, created_by, created_at, expires_at,
            allow_download, show_location)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(link.id.to_string())
    .bind(link.album_id.to_string())
    .bind(link.library_id.to_string())
    .bind(token_hash)
    .bind(link.created_by.map(|u| u.to_string()))
    .bind(ts(link.created_at))
    .bind(ts(link.expires_at))
    .bind(link.allow_download)
    .bind(link.show_location)
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn by_id(pool: &SqlitePool, id: ShareLinkId) -> AppResult<Option<ShareLink>> {
    let row = sqlx::query(select!("WHERE id = ?1"))
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(link).transpose()
}

pub async fn by_hash(pool: &SqlitePool, token_hash: &str) -> AppResult<Option<ShareLink>> {
    let row = sqlx::query(select!("WHERE token_hash = ?1"))
        .bind(token_hash)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(link).transpose()
}

pub async fn of_album(pool: &SqlitePool, album: AlbumId) -> AppResult<Vec<ShareLink>> {
    let rows = sqlx::query(select!("WHERE album_id = ?1 ORDER BY created_at DESC, id"))
        .bind(album.to_string())
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter().map(link).collect()
}

pub async fn of_library(pool: &SqlitePool, library: LibraryId) -> AppResult<Vec<ShareLink>> {
    let rows = sqlx::query(select!("WHERE library_id = ?1 ORDER BY created_at DESC, id"))
        .bind(library.to_string())
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter().map(link).collect()
}

pub async fn revoke(pool: &SqlitePool, id: ShareLinkId, at: OffsetDateTime) -> AppResult<()> {
    sqlx::query("UPDATE share_links SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL")
        .bind(id.to_string())
        .bind(ts(at))
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn touch(pool: &SqlitePool, id: ShareLinkId, at: OffsetDateTime) -> AppResult<()> {
    sqlx::query("UPDATE share_links SET last_used_at = ?2 WHERE id = ?1")
        .bind(id.to_string())
        .bind(ts(at))
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}
