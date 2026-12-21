//! Trash (LIB-03.6): hiding, restoring and removing media from the catalog,
//! and the files that scans leave out afterwards. Files are never touched.

use super::Pool;
use super::convert::*;
use imgstow_application::AppResult;
use imgstow_application::model::{ExcludedFile, FileDeletionEntry, ManagedCopy, PurgePreview};
use imgstow_domain::{AssetId, LibraryId, RelativeMediaPath, StorageRootId};
use time::OffsetDateTime;

/// Moves media to the trash (`at` set) or restores them (`at` absent). Each
/// change bumps the asset's revision, like every other change of the row.
pub async fn set_trashed(
    pool: &Pool,
    library: LibraryId,
    ids: &[AssetId],
    at: Option<OffsetDateTime>,
) -> AppResult<u64> {
    let (sql, companions) = if at.is_some() {
        (
            "UPDATE assets SET trashed_at = $1, revision = revision + 1, updated_at = $2
              WHERE id = $3 AND library_id = $4 AND trashed_at IS NULL",
            "UPDATE assets SET trashed_at = $1, revision = revision + 1, updated_at = $2
              WHERE paired_photo_id = $3 AND library_id = $4 AND trashed_at IS NULL",
        )
    } else {
        (
            "UPDATE assets SET trashed_at = $1, revision = revision + 1, updated_at = $2
              WHERE id = $3 AND library_id = $4 AND trashed_at IS NOT NULL",
            "UPDATE assets SET trashed_at = $1, revision = revision + 1, updated_at = $2
              WHERE paired_photo_id = $3 AND library_id = $4 AND trashed_at IS NOT NULL",
        )
    };
    let at = at.map(ts);
    let now = now();
    let library = library.to_string();
    let mut changed = 0;
    let mut tx = super::convert::write_tx(pool).await?;
    // The video of a Live Photo follows its photo (ADR 0045).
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
        sqlx::query(companions)
            .bind(&at)
            .bind(&now)
            .bind(id.to_string())
            .bind(&library)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(changed)
}

/// Removes trashed media from the catalog in one transaction and remembers
/// their files (path, size and modification time) as excluded from scans.
pub async fn purge(pool: &Pool, library: LibraryId, ids: &[AssetId]) -> AppResult<u64> {
    let now = now();
    let library = library.to_string();
    let mut removed = 0;
    let mut tx = super::convert::write_tx(pool).await?;
    // The video of a Live Photo goes with its photo, and before it: it points
    // to the photo (ADR 0045). It is not counted.
    let mut all: Vec<(String, bool)> = Vec::new();
    for id in ids {
        let companions: Vec<String> = sqlx::query_scalar("SELECT id FROM assets WHERE paired_photo_id = $1")
            .bind(id.to_string())
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
        all.extend(companions.into_iter().map(|c| (c, false)));
        all.push((id.to_string(), true));
    }
    for (id, counted) in all {
        let trashed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM assets WHERE id = $1 AND library_id = $2 AND trashed_at IS NOT NULL)",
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
             SELECT storage_root_id, relative_path, size_bytes, modified_at_ns, $2
               FROM asset_locations WHERE asset_id = $1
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
            "DELETE FROM album_items WHERE asset_id = $1",
            "UPDATE albums SET cover_asset_id = NULL WHERE cover_asset_id = $1",
            "DELETE FROM asset_tags WHERE asset_id = $1",
            "DELETE FROM edit_revisions WHERE variant_id IN (SELECT id FROM edit_variants WHERE asset_id = $1)",
            "DELETE FROM edit_variants WHERE asset_id = $1",
            "DELETE FROM asset_locations WHERE asset_id = $1",
            "DELETE FROM assets WHERE id = $1",
        ] {
            sqlx::query(sql).bind(&id).execute(&mut *tx).await.map_err(db_err)?;
        }
        removed += u64::from(counted);
    }
    tx.commit().await.map_err(db_err)?;
    Ok(removed)
}

/// Trashed media, longest in the trash first.
pub async fn trashed(
    pool: &Pool,
    library: LibraryId,
    before: Option<OffsetDateTime>,
    limit: u32,
) -> AppResult<Vec<AssetId>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM assets WHERE library_id = $1 AND trashed_at IS NOT NULL
            AND ($2 IS NULL OR trashed_at < $2)
          ORDER BY trashed_at, id LIMIT $3",
    )
    .bind(library.to_string())
    .bind(before.map(ts))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    ids.iter().map(|id| id.parse().map_err(|_| corrupt("id", id))).collect()
}

pub async fn set_retention(pool: &Pool, library: LibraryId, days: u32) -> AppResult<()> {
    sqlx::query("UPDATE libraries SET trash_retention_days = $1 WHERE id = $2")
        .bind(i64::from(days))
        .bind(library.to_string())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn find_exclusion(
    pool: &Pool,
    root: StorageRootId,
    path: &RelativeMediaPath,
) -> AppResult<Option<ExcludedFile>> {
    let row: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT size_bytes, modified_at_ns FROM excluded_files WHERE storage_root_id = $1 AND relative_path = $2",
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

pub async fn remove_exclusion(pool: &Pool, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<()> {
    sqlx::query("DELETE FROM excluded_files WHERE storage_root_id = $1 AND relative_path = $2")
        .bind(root.to_string())
        .bind(path.as_str())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// Selection of trashed media: some of them, or all of the library's trash.
/// The SQL part holds only placeholders (`$2` onwards, after the library's
/// `$1`), no values, so the dynamic statements built from it are safe.
fn selection(ids: Option<&[AssetId]>) -> (String, Vec<String>) {
    match ids {
        None => (String::new(), Vec::new()),
        Some(ids) => {
            let marks = (2..ids.len() + 2)
                .map(|i| format!("${i}"))
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!(" AND a.id IN ({marks})"),
                ids.iter().map(ToString::to_string).collect(),
            )
        }
    }
}

/// Present copies of trashed media in managed folders (ADR 0028).
pub async fn managed_copies(pool: &Pool, library: LibraryId, ids: Option<&[AssetId]>) -> AppResult<Vec<ManagedCopy>> {
    let (filter, bound) = selection(ids);
    let sql = format!(
        "SELECT l.asset_id, l.storage_root_id, l.relative_path, l.size_bytes, l.modified_at_ns
           FROM assets a
           JOIN asset_locations l ON l.asset_id = a.id
           JOIN storage_roots r ON r.id = l.storage_root_id
          WHERE a.library_id = $1 AND a.trashed_at IS NOT NULL AND l.presence = 'present'
            AND r.access_mode = 'read_write'{filter}
          ORDER BY l.storage_root_id, l.relative_path"
    );
    let mut query = sqlx::query_as::<_, (String, String, String, i64, Option<i64>)>(sqlx::AssertSqlSafe(sql))
        .bind(library.to_string());
    for id in &bound {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(db_err)?;
    rows.into_iter()
        .map(|(asset, root, path, size, mtime)| {
            Ok(ManagedCopy {
                asset_id: asset.parse().map_err(|_| corrupt("asset_id", &asset))?,
                storage_root_id: root.parse().map_err(|_| corrupt("storage_root_id", &root))?,
                relative_path: RelativeMediaPath::new(&path).map_err(|_| corrupt("relative_path", &path))?,
                size_bytes: ucount("size_bytes", size)?,
                modified_at: mtime_from_ns(mtime)?,
            })
        })
        .collect()
}

/// What removing these trashed media (or the whole trash) would touch.
pub async fn purge_preview(pool: &Pool, library: LibraryId, ids: Option<&[AssetId]>) -> AppResult<PurgePreview> {
    let (filter, bound) = selection(ids);
    // Two simple queries keep the parameter numbering obvious.
    let count_sql =
        format!("SELECT COUNT(*) FROM assets a WHERE a.library_id = $1 AND a.trashed_at IS NOT NULL{filter}");
    let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(count_sql)).bind(library.to_string());
    for id in &bound {
        query = query.bind(id);
    }
    let media = ucount("media", query.fetch_one(pool).await.map_err(db_err)?)?;
    let copies_sql = format!(
        "SELECT COALESCE(SUM(CASE WHEN r.access_mode = 'read_write' THEN 1 ELSE 0 END), 0),
                CAST(COALESCE(SUM(CASE WHEN r.access_mode = 'read_write' THEN l.size_bytes ELSE 0 END), 0) AS BIGINT),
                COALESCE(SUM(CASE WHEN r.access_mode = 'read_only' THEN 1 ELSE 0 END), 0)
           FROM assets a
           JOIN asset_locations l ON l.asset_id = a.id AND l.presence = 'present'
           JOIN storage_roots r ON r.id = l.storage_root_id
          WHERE a.library_id = $1 AND a.trashed_at IS NOT NULL{filter}"
    );
    let mut query = sqlx::query_as::<_, (i64, i64, i64)>(sqlx::AssertSqlSafe(copies_sql)).bind(library.to_string());
    for id in &bound {
        query = query.bind(id);
    }
    let (managed, bytes, referenced) = query.fetch_one(pool).await.map_err(db_err)?;
    Ok(PurgePreview {
        media,
        managed_files: ucount("managed_files", managed)?,
        managed_bytes: ucount("managed_bytes", bytes)?,
        referenced_files: ucount("referenced_files", referenced)?,
    })
}

/// Journals the files about to be deleted; returns their journal ids.
pub async fn plan_file_deletions(pool: &Pool, library: LibraryId, copies: &[ManagedCopy]) -> AppResult<Vec<i64>> {
    let now = now();
    let mut ids = Vec::with_capacity(copies.len());
    let mut tx = super::convert::write_tx(pool).await?;
    for copy in copies {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO file_deletions
               (library_id, asset_id, storage_root_id, relative_path, size_bytes, modified_at_ns, state, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, 'planned', $7) RETURNING id",
        )
        .bind(library.to_string())
        .bind(copy.asset_id.to_string())
        .bind(copy.storage_root_id.to_string())
        .bind(copy.relative_path.as_str())
        .bind(count(copy.size_bytes))
        .bind(mtime_ns(copy.modified_at))
        .bind(&now)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        ids.push(id);
    }
    tx.commit().await.map_err(db_err)?;
    Ok(ids)
}

/// Records the outcome of one journaled deletion.
pub async fn finish_file_deletion(pool: &Pool, id: i64, state: &str, message: Option<&str>) -> AppResult<()> {
    sqlx::query(
        "UPDATE file_deletions SET state = $2, message = $3, finished_at = $4 WHERE id = $1 AND state = 'planned'",
    )
    .bind(id)
    .bind(state)
    .bind(message)
    .bind(now())
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Closes deletions a previous run left open; returns how many.
pub async fn close_open_file_deletions(pool: &Pool, message: &str) -> AppResult<u64> {
    Ok(sqlx::query(
        "UPDATE file_deletions SET state = 'failed', message = $1, finished_at = $2 WHERE state = 'planned'",
    )
    .bind(message)
    .bind(now())
    .execute(pool)
    .await
    .map_err(db_err)?
    .rows_affected())
}

/// asset, root, path, size, state, message, created_at
type JournalRow = (String, String, String, i64, String, Option<String>, String);

/// The deletion journal of a library, newest first.
pub async fn file_deletions(pool: &Pool, library: LibraryId, limit: u32) -> AppResult<Vec<FileDeletionEntry>> {
    let rows: Vec<JournalRow> = sqlx::query_as(
        "SELECT asset_id, storage_root_id, relative_path, size_bytes, state, message, created_at
           FROM file_deletions WHERE library_id = $1 ORDER BY id DESC LIMIT $2",
    )
    .bind(library.to_string())
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter()
        .map(|(asset, root, path, size, state, message, created)| {
            Ok(FileDeletionEntry {
                asset_id: asset.parse().map_err(|_| corrupt("asset_id", &asset))?,
                storage_root_id: root.parse().map_err(|_| corrupt("storage_root_id", &root))?,
                relative_path: path,
                size_bytes: ucount("size_bytes", size)?,
                state,
                message,
                created_at: parse_ts("created_at", &created)?,
            })
        })
        .collect()
}
