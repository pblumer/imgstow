//! Transfers to other storage and their per-medium journal (STO-03, ADR 0049).
//! As for imports, the journal state of an item and the catalog change in one
//! transaction: a copy is never in the catalog without its journal record, and
//! a moved source's location disappears together with the item's `cleaned`.

use crate::convert::*;
use crate::repo::insert_location_row;
use imgstow_application::model::NewLocation;
use imgstow_application::transfer::{
    SourceLocation, Transfer, TransferItem, TransferItemState, TransferMode, TransferSource, TransferStatus,
    TransferSummary,
};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AssetId, JobId, LibraryId, LocationId, RelativeMediaPath, StorageRootId, TransferId};
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteRow;

macro_rules! transfer_columns {
    () => {
        "id, library_id, target_root_id, mode, status, copy_job_id, message, already_there, unavailable, created_at"
    };
}

fn parse_path(column: &str, value: String) -> AppResult<RelativeMediaPath> {
    RelativeMediaPath::new(value.clone()).map_err(|_| corrupt(column, value))
}

async fn transfer_from_row(pool: &SqlitePool, row: &SqliteRow) -> AppResult<Transfer> {
    let id: TransferId = get_id(row, "id")?;
    let mut summary = summary(pool, id).await?;
    summary.already_there = ucount("already_there", get(row, "already_there")?)?;
    summary.unavailable = ucount("unavailable", get(row, "unavailable")?)?;
    Ok(Transfer {
        id,
        library_id: get_id(row, "library_id")?,
        target_root_id: get_id(row, "target_root_id")?,
        mode: get_enum(row, "mode", TransferMode::parse)?,
        status: get_enum(row, "status", TransferStatus::parse)?,
        copy_job_id: get_opt_id(row, "copy_job_id")?,
        message: get(row, "message")?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        summary,
    })
}

async fn summary(pool: &SqlitePool, id: TransferId) -> AppResult<TransferSummary> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT state, COUNT(*), COALESCE(SUM(size_bytes), 0) FROM transfer_items
          WHERE transfer_id = ?1 GROUP BY state",
    )
    .bind(id.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut s = TransferSummary::default();
    for (state, n, bytes) in rows {
        let n = ucount("count", n)?;
        s.media += n;
        s.bytes += ucount("size_bytes", bytes)?;
        match TransferItemState::parse(&state).ok_or_else(|| corrupt("state", &state))? {
            TransferItemState::Committed => s.committed += n,
            TransferItemState::Cleaned => {
                s.committed += n;
                s.cleaned += n;
            }
            TransferItemState::Kept => {
                s.committed += n;
                s.kept += n;
            }
            TransferItemState::Skipped => s.skipped += n,
            TransferItemState::Failed => s.failed += n,
            _ => {}
        }
    }
    Ok(s)
}

pub async fn sources(
    pool: &SqlitePool,
    library: LibraryId,
    target: StorageRootId,
    assets: Option<&[AssetId]>,
    from_root: Option<StorageRootId>,
) -> AppResult<Vec<TransferSource>> {
    let selected = assets.map(|ids| {
        serde_json::Value::Array(ids.iter().map(|id| serde_json::Value::String(id.to_string())).collect()).to_string()
    });
    let rows = sqlx::query(
        "WITH chosen AS (
           SELECT a.id AS asset_id,
                  EXISTS (SELECT 1 FROM asset_locations t
                           WHERE t.asset_id = a.id AND t.storage_root_id = ?2 AND t.presence = 'present') AS on_target,
                  (SELECT l.id FROM asset_locations l JOIN storage_roots r ON r.id = l.storage_root_id
                    WHERE l.asset_id = a.id AND l.presence = 'present' AND r.availability <> 'offline'
                      AND l.storage_root_id <> ?2
                    ORDER BY (r.provider = 'filesystem') DESC, (r.availability = 'online') DESC, l.id
                    LIMIT 1) AS location_id
             FROM assets a
            WHERE a.library_id = ?1 AND a.trashed_at IS NULL
              AND (?3 IS NULL
                   OR a.id IN (SELECT value FROM json_each(?3))
                   OR a.paired_photo_id IN (SELECT value FROM json_each(?3)))
              AND (?4 IS NULL
                   OR EXISTS (SELECT 1 FROM asset_locations s WHERE s.asset_id = a.id AND s.storage_root_id = ?4))
         )
         SELECT c.asset_id, c.on_target, l.id AS location_id, l.storage_root_id, l.relative_path, l.sidecar_path,
                l.size_bytes, l.content_sha256
           FROM chosen c LEFT JOIN asset_locations l ON l.id = c.location_id
          ORDER BY l.storage_root_id, l.relative_path",
    )
    .bind(library.to_string())
    .bind(target.to_string())
    .bind(selected)
    .bind(from_root.map(|r| r.to_string()))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter()
        .map(|row| {
            let location = match get_opt_id::<LocationId>(row, "location_id")? {
                None => None,
                Some(id) => Some(SourceLocation {
                    id,
                    root: get_id(row, "storage_root_id")?,
                    path: parse_path("relative_path", get(row, "relative_path")?)?,
                    sidecar: get::<Option<String>>(row, "sidecar_path")?
                        .map(|p| parse_path("sidecar_path", p))
                        .transpose()?,
                    size_bytes: ucount("size_bytes", get(row, "size_bytes")?)?,
                    sha256: get(row, "content_sha256")?,
                }),
            };
            Ok(TransferSource {
                asset_id: get_id(row, "asset_id")?,
                on_target: get::<i64>(row, "on_target")? != 0,
                location,
            })
        })
        .collect()
}

pub async fn insert(pool: &SqlitePool, transfer: &Transfer, items: &[TransferItem]) -> AppResult<()> {
    let id = transfer.id.to_string();
    let mut tx = write_tx(pool).await?;
    sqlx::query(
        "INSERT INTO transfers
           (id, library_id, target_root_id, mode, status, copy_job_id, message, already_there, unavailable, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, ?9)",
    )
    .bind(&id)
    .bind(transfer.library_id.to_string())
    .bind(transfer.target_root_id.to_string())
    .bind(transfer.mode.as_str())
    .bind(transfer.status.as_str())
    .bind(&transfer.message)
    .bind(count(transfer.summary.already_there))
    .bind(count(transfer.summary.unavailable))
    .bind(ts(transfer.created_at))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    for item in items {
        sqlx::query(
            "INSERT INTO transfer_items
               (transfer_id, seq, id, asset_id, source_location_id, source_root_id, source_path, source_sidecar,
                size_bytes, sha256, target_path, target_key, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )
        .bind(&id)
        .bind(count(item.seq))
        .bind(item.id.to_string())
        .bind(item.asset_id.to_string())
        .bind(item.source_location_id.to_string())
        .bind(item.source_root_id.to_string())
        .bind(item.source_path.as_str())
        .bind(item.source_sidecar.as_ref().map(RelativeMediaPath::as_str))
        .bind(count(item.size_bytes))
        .bind(&item.sha256)
        .bind(item.target_path.as_str())
        .bind(item.target_path.collision_key())
        .bind(item.state.as_str())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

pub async fn get_one(pool: &SqlitePool, id: TransferId) -> AppResult<Option<Transfer>> {
    let row = sqlx::query(concat!("SELECT ", transfer_columns!(), " FROM transfers WHERE id = ?1"))
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    match row {
        Some(row) => Ok(Some(transfer_from_row(pool, &row).await?)),
        None => Ok(None),
    }
}

pub async fn list(pool: &SqlitePool, library: LibraryId, limit: u32) -> AppResult<Vec<Transfer>> {
    let rows = sqlx::query(concat!(
        "SELECT ",
        transfer_columns!(),
        " FROM transfers WHERE library_id = ?1 AND status <> 'discarded' ORDER BY created_at DESC, id DESC LIMIT ?2"
    ))
    .bind(library.to_string())
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(transfer_from_row(pool, row).await?);
    }
    Ok(out)
}

pub async fn with_status(pool: &SqlitePool, status: TransferStatus) -> AppResult<Vec<Transfer>> {
    let rows = sqlx::query(concat!(
        "SELECT ",
        transfer_columns!(),
        " FROM transfers WHERE status = ?1"
    ))
    .bind(status.as_str())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(transfer_from_row(pool, row).await?);
    }
    Ok(out)
}

pub async fn set_status(
    pool: &SqlitePool,
    id: TransferId,
    status: TransferStatus,
    job: Option<JobId>,
    message: Option<&str>,
) -> AppResult<()> {
    let changed = sqlx::query(
        "UPDATE transfers SET status = ?2, copy_job_id = COALESCE(?3, copy_job_id), message = ?4 WHERE id = ?1",
    )
    .bind(id.to_string())
    .bind(status.as_str())
    .bind(job.map(|j| j.to_string()))
    .bind(message)
    .execute(pool)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::NotFound(format!("transfer {id}")));
    }
    Ok(())
}

pub async fn pending_items(
    pool: &SqlitePool,
    id: TransferId,
    after: Option<u64>,
    limit: u32,
) -> AppResult<Vec<TransferItem>> {
    let rows = sqlx::query(
        "SELECT i.seq, i.id, i.asset_id, i.source_location_id, i.source_root_id, i.source_path, i.source_sidecar,
                i.size_bytes, i.sha256, i.target_path, i.state
           FROM transfer_items i JOIN transfers t ON t.id = i.transfer_id
          WHERE i.transfer_id = ?1 AND i.seq > ?2
            AND (i.state IN ('planned', 'staged', 'published') OR (i.state = 'committed' AND t.mode = 'move'))
          ORDER BY i.seq LIMIT ?3",
    )
    .bind(id.to_string())
    .bind(after.map_or(-1, count))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter()
        .map(|row| {
            let staging: String = get(row, "id")?;
            Ok(TransferItem {
                seq: ucount("seq", get(row, "seq")?)?,
                id: staging.parse().map_err(|_| corrupt("transfer_items.id", &staging))?,
                asset_id: get_id(row, "asset_id")?,
                source_location_id: get_id(row, "source_location_id")?,
                source_root_id: get_id(row, "source_root_id")?,
                source_path: parse_path("source_path", get(row, "source_path")?)?,
                source_sidecar: get::<Option<String>>(row, "source_sidecar")?
                    .map(|p| parse_path("source_sidecar", p))
                    .transpose()?,
                size_bytes: ucount("size_bytes", get(row, "size_bytes")?)?,
                sha256: get(row, "sha256")?,
                target_path: parse_path("target_path", get(row, "target_path")?)?,
                state: get_enum(row, "state", TransferItemState::parse)?,
            })
        })
        .collect()
}

pub async fn set_item_state(
    pool: &SqlitePool,
    id: TransferId,
    seq: u64,
    state: TransferItemState,
    message: Option<&str>,
) -> AppResult<()> {
    sqlx::query("UPDATE transfer_items SET state = ?3, message = ?4 WHERE transfer_id = ?1 AND seq = ?2")
        .bind(id.to_string())
        .bind(count(seq))
        .bind(state.as_str())
        .bind(message)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn retarget_item(pool: &SqlitePool, id: TransferId, seq: u64, target: &RelativeMediaPath) -> AppResult<()> {
    sqlx::query("UPDATE transfer_items SET target_path = ?3, target_key = ?4 WHERE transfer_id = ?1 AND seq = ?2")
        .bind(id.to_string())
        .bind(count(seq))
        .bind(target.as_str())
        .bind(target.collision_key())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn commit_item(
    pool: &SqlitePool,
    id: TransferId,
    seq: u64,
    location: &NewLocation,
    job: JobId,
) -> AppResult<()> {
    let mut tx = write_tx(pool).await?;
    let changed = sqlx::query(
        "UPDATE transfer_items SET state = 'committed', message = NULL
          WHERE transfer_id = ?1 AND seq = ?2 AND state = 'published' AND asset_id = ?3",
    )
    .bind(id.to_string())
    .bind(count(seq))
    .bind(location.asset_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::Conflict(format!(
            "transfer item {seq} is not waiting for its catalog entry"
        )));
    }
    let now = now();
    insert_location_row(&mut tx, location, job, &now).await?;
    sqlx::query("UPDATE asset_locations SET verified_at = ?2 WHERE id = ?1")
        .bind(location.id.to_string())
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

pub async fn clean_item(pool: &SqlitePool, id: TransferId, seq: u64, source: LocationId) -> AppResult<()> {
    let mut tx = write_tx(pool).await?;
    let changed = sqlx::query(
        "UPDATE transfer_items SET state = 'cleaned', message = NULL
          WHERE transfer_id = ?1 AND seq = ?2 AND state = 'committed' AND source_location_id = ?3",
    )
    .bind(id.to_string())
    .bind(count(seq))
    .bind(source.to_string())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::Conflict(format!(
            "transfer item {seq} has no source to clean up"
        )));
    }
    sqlx::query("DELETE FROM asset_locations WHERE id = ?1")
        .bind(source.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}
