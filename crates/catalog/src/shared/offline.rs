//! Offline pins and the offline store's contents (STO-03, ADR 0050).

use super::convert::*;
use super::{Db, Pool};
use imgstow_application::offline::{OfflineState, OfflineWanted};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AlbumId, AssetId, LibraryId, MediaFormat, StorageRootId};
use sqlx::QueryBuilder;

/// Pinned media, directly or through an album, with the videos of pinned
/// Live Photos; trashed media do not count. `$1` is a library or NULL.
macro_rules! pinned_media {
    () => {
        "WITH pinned(id) AS (
            SELECT asset_id FROM offline_pinned_assets WHERE $1 IS NULL OR library_id = $1
            UNION
            SELECT i.asset_id FROM offline_pinned_albums p JOIN album_items i ON i.album_id = p.album_id
             WHERE $1 IS NULL OR p.library_id = $1
         ),
         media(id) AS (
            SELECT a.id FROM assets a JOIN pinned p ON p.id = a.id WHERE a.trashed_at IS NULL
            UNION
            SELECT v.id FROM assets v JOIN pinned p ON v.paired_photo_id = p.id WHERE v.trashed_at IS NULL
         )"
    };
}

pub async fn set_pins(
    pool: &Pool,
    library: LibraryId,
    assets: &[AssetId],
    albums: &[AlbumId],
    pinned: bool,
) -> AppResult<()> {
    let mut tx = pool.begin().await.map_err(db_err)?;
    let now = now();
    for chunk in assets.chunks(500) {
        let mut query: QueryBuilder<Db> = if pinned {
            let mut q = QueryBuilder::new(
                "INSERT INTO offline_pinned_assets (asset_id, library_id, pinned_at)
                 SELECT id, library_id, ",
            );
            q.push_bind(now.clone());
            q.push(" FROM assets WHERE library_id = ");
            q
        } else {
            QueryBuilder::new("DELETE FROM offline_pinned_assets WHERE library_id = ")
        };
        query.push_bind(library.to_string());
        query.push(if pinned { " AND id IN (" } else { " AND asset_id IN (" });
        let mut list = query.separated(", ");
        for id in chunk {
            list.push_bind(id.to_string());
        }
        query.push(if pinned { ") ON CONFLICT DO NOTHING" } else { ")" });
        query.build().execute(&mut *tx).await.map_err(db_err)?;
    }
    for chunk in albums.chunks(500) {
        let mut query: QueryBuilder<Db> = if pinned {
            let mut q = QueryBuilder::new(
                "INSERT INTO offline_pinned_albums (album_id, library_id, pinned_at)
                 SELECT id, library_id, ",
            );
            q.push_bind(now.clone());
            q.push(" FROM albums WHERE kind = 'album' AND library_id = ");
            q
        } else {
            QueryBuilder::new("DELETE FROM offline_pinned_albums WHERE library_id = ")
        };
        query.push_bind(library.to_string());
        query.push(if pinned { " AND id IN (" } else { " AND album_id IN (" });
        let mut list = query.separated(", ");
        for id in chunk {
            list.push_bind(id.to_string());
        }
        query.push(if pinned { ") ON CONFLICT DO NOTHING" } else { ")" });
        query.build().execute(&mut *tx).await.map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)
}

pub async fn wanted(pool: &Pool, library: Option<LibraryId>) -> AppResult<Vec<OfflineWanted>> {
    let rows = sqlx::query(concat!(
        pinned_media!(),
        "
        SELECT x.*, EXISTS (SELECT 1 FROM offline_copies o WHERE o.sha256 = x.sha256) AS stored
          FROM (
            SELECT m.id AS asset_id, a.library_id,
                   (SELECT l.content_sha256 FROM asset_locations l WHERE l.asset_id = m.id
                     ORDER BY (l.presence = 'present') DESC, l.id LIMIT 1) AS sha256,
                   (SELECT l.size_bytes FROM asset_locations l WHERE l.asset_id = m.id
                     ORDER BY (l.presence = 'present') DESC, l.id LIMIT 1) AS size_bytes,
                   (SELECT string_agg(l.storage_root_id, ',') FROM asset_locations l
                      JOIN storage_roots r ON r.id = l.storage_root_id
                     WHERE l.asset_id = m.id AND l.presence = 'present'
                       AND r.provider = 'filesystem' AND r.availability <> 'offline') AS local_roots
              FROM media m JOIN assets a ON a.id = m.id
          ) x
         WHERE x.sha256 IS NOT NULL
         ORDER BY x.asset_id"
    ))
    .bind(library.map(|l| l.to_string()))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter()
        .map(|row| {
            let local: Option<String> = get(row, "local_roots")?;
            let local_roots = local
                .unwrap_or_default()
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| s.parse::<StorageRootId>().map_err(|_| corrupt("local_roots", s)))
                .collect::<AppResult<Vec<_>>>()?;
            Ok(OfflineWanted {
                library: get_id(row, "library_id")?,
                asset: get_id(row, "asset_id")?,
                sha256: get(row, "sha256")?,
                size_bytes: ucount("size_bytes", get(row, "size_bytes")?)?,
                stored: get(row, "stored")?,
                local_roots,
            })
        })
        .collect()
}

pub async fn pinned_albums(pool: &Pool, library: LibraryId) -> AppResult<Vec<AlbumId>> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT album_id FROM offline_pinned_albums WHERE library_id = $1 ORDER BY album_id")
            .bind(library.to_string())
            .fetch_all(pool)
            .await
            .map_err(db_err)?;
    ids.into_iter()
        .map(|id| id.parse().map_err(|_| corrupt("album_id", id)))
        .collect()
}

pub async fn libraries_with_pins(pool: &Pool) -> AppResult<Vec<LibraryId>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT library_id FROM offline_pinned_assets
         UNION SELECT library_id FROM offline_pinned_albums",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    ids.into_iter()
        .map(|id| id.parse().map_err(|_| corrupt("library_id", id)))
        .collect()
}

pub async fn state(pool: &Pool, asset: AssetId) -> AppResult<OfflineState> {
    let row = sqlx::query(
        "SELECT
           EXISTS (SELECT 1 FROM offline_pinned_assets p
                    WHERE p.asset_id = $1 OR p.asset_id = (SELECT paired_photo_id FROM assets WHERE id = $1))
           OR EXISTS (SELECT 1 FROM offline_pinned_albums p JOIN album_items i ON i.album_id = p.album_id
                    WHERE i.asset_id = $1 OR i.asset_id = (SELECT paired_photo_id FROM assets WHERE id = $1))
             AS pinned,
           EXISTS (SELECT 1 FROM asset_locations l JOIN offline_copies o ON o.sha256 = l.content_sha256
                    WHERE l.asset_id = $1) AS stored",
    )
    .bind(asset.to_string())
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    Ok(OfflineState {
        pinned: get(&row, "pinned")?,
        stored: get(&row, "stored")?,
    })
}

pub async fn original(pool: &Pool, asset: AssetId) -> AppResult<Option<(LibraryId, String, MediaFormat)>> {
    let row = sqlx::query(
        "SELECT a.library_id, a.format, l.content_sha256
           FROM assets a JOIN asset_locations l ON l.asset_id = a.id
           JOIN offline_copies o ON o.sha256 = l.content_sha256
          WHERE a.id = $1 LIMIT 1",
    )
    .bind(asset.to_string())
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    let Some(row) = row else { return Ok(None) };
    let format: String = get(&row, "format")?;
    let format = MediaFormat::parse(&format).ok_or_else(|| corrupt("format", &format))?;
    Ok(Some((
        get_id(&row, "library_id")?,
        get(&row, "content_sha256")?,
        format,
    )))
}

pub async fn record(pool: &Pool, sha256: &str, size: u64) -> AppResult<()> {
    if sha256.len() != 64 {
        return Err(AppError::internal("invalid content hash"));
    }
    sqlx::query(
        "INSERT INTO offline_copies (sha256, size_bytes, stored_at) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(sha256)
    .bind(count(size))
    .bind(now())
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn forget(pool: &Pool, sha256: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM offline_copies WHERE sha256 = $1")
        .bind(sha256)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn copies(pool: &Pool) -> AppResult<Vec<String>> {
    sqlx::query_scalar("SELECT sha256 FROM offline_copies ORDER BY sha256")
        .fetch_all(pool)
        .await
        .map_err(db_err)
}
