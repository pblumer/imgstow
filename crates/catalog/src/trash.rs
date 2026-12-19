//! Trash (LIB-03.6): hiding, restoring and removing media from the catalog,
//! and the files that scans leave out afterwards. Files are never touched.

use crate::convert::*;
use imgstow_application::AppResult;
use imgstow_application::model::ExcludedFile;
use imgstow_domain::{AssetId, LibraryId, RelativeMediaPath, StorageRootId};
use sqlx::SqlitePool;
use time::OffsetDateTime;

/// Moves media to the trash (`at` set) or restores them (`at` absent). Each
/// change bumps the asset's revision, like every other change of the row.
pub async fn set_trashed(
    pool: &SqlitePool,
    library: LibraryId,
    ids: &[AssetId],
    at: Option<OffsetDateTime>,
) -> AppResult<u64> {
    let sql = if at.is_some() {
        "UPDATE assets SET trashed_at = ?1, revision = revision + 1, updated_at = ?2
          WHERE id = ?3 AND library_id = ?4 AND trashed_at IS NULL"
    } else {
        "UPDATE assets SET trashed_at = ?1, revision = revision + 1, updated_at = ?2
          WHERE id = ?3 AND library_id = ?4 AND trashed_at IS NOT NULL"
    };
    let at = at.map(ts);
    let now = now();
    let library = library.to_string();
    let mut changed = 0;
    let mut tx = pool.begin().await.map_err(db_err)?;
    for id in ids {
        changed += sqlx::query(sql)
            .bind(&at)
            .bind(&now)
            .bind(id.to_string())
            .bind(&library)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?
            .rows_affected();
    }
    tx.commit().await.map_err(db_err)?;
    Ok(changed)
}

/// Removes trashed media from the catalog in one transaction and remembers
/// their files (path, size and modification time) as excluded from scans.
pub async fn purge(pool: &SqlitePool, library: LibraryId, ids: &[AssetId]) -> AppResult<u64> {
    let now = now();
    let library = library.to_string();
    let mut removed = 0;
    let mut tx = pool.begin().await.map_err(db_err)?;
    for id in ids {
        let id = id.to_string();
        let trashed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM assets WHERE id = ?1 AND library_id = ?2 AND trashed_at IS NOT NULL)",
        )
        .bind(&id)
        .bind(&library)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        if !trashed {
            continue;
        }
        sqlx::query(
            "INSERT INTO excluded_files (storage_root_id, relative_path, size_bytes, modified_at_ns, excluded_at)
             SELECT storage_root_id, relative_path, size_bytes, modified_at_ns, ?2
               FROM asset_locations WHERE asset_id = ?1
             ON CONFLICT (storage_root_id, relative_path) DO UPDATE SET
               size_bytes = excluded.size_bytes, modified_at_ns = excluded.modified_at_ns,
               excluded_at = excluded.excluded_at",
        )
        .bind(&id)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        for sql in [
            "DELETE FROM album_items WHERE asset_id = ?1",
            "UPDATE albums SET cover_asset_id = NULL WHERE cover_asset_id = ?1",
            "DELETE FROM asset_tags WHERE asset_id = ?1",
            "DELETE FROM asset_locations WHERE asset_id = ?1",
            "DELETE FROM assets WHERE id = ?1",
        ] {
            sqlx::query(sql).bind(&id).execute(&mut *tx).await.map_err(db_err)?;
        }
        removed += 1;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(removed)
}

/// Trashed media, longest in the trash first.
pub async fn trashed(
    pool: &SqlitePool,
    library: LibraryId,
    before: Option<OffsetDateTime>,
    limit: u32,
) -> AppResult<Vec<AssetId>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM assets WHERE library_id = ?1 AND trashed_at IS NOT NULL
            AND (?2 IS NULL OR trashed_at < ?2)
          ORDER BY trashed_at, id LIMIT ?3",
    )
    .bind(library.to_string())
    .bind(before.map(ts))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    ids.iter().map(|id| id.parse().map_err(|_| corrupt("id", id))).collect()
}

pub async fn set_retention(pool: &SqlitePool, library: LibraryId, days: u32) -> AppResult<()> {
    sqlx::query("UPDATE libraries SET trash_retention_days = ?1 WHERE id = ?2")
        .bind(i64::from(days))
        .bind(library.to_string())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn find_exclusion(
    pool: &SqlitePool,
    root: StorageRootId,
    path: &RelativeMediaPath,
) -> AppResult<Option<ExcludedFile>> {
    let row: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT size_bytes, modified_at_ns FROM excluded_files WHERE storage_root_id = ?1 AND relative_path = ?2",
    )
    .bind(root.to_string())
    .bind(path.as_str())
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    row.map(|(size, mtime)| {
        Ok(ExcludedFile {
            size_bytes: ucount("size_bytes", size)?,
            modified_at: mtime_from_ns(mtime)?,
        })
    })
    .transpose()
}

pub async fn remove_exclusion(pool: &SqlitePool, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<()> {
    sqlx::query("DELETE FROM excluded_files WHERE storage_root_id = ?1 AND relative_path = ?2")
        .bind(root.to_string())
        .bind(path.as_str())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}
