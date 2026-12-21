//! Imports into managed folders and their per-file journal (LIB-01.2, IMP-01,
//! CAT-05). The journal state of an item and the catalog entry of its medium
//! change in the same transaction, so a crash leaves either the old or the new
//! state, never a medium without its journal record.

use super::convert::*;
use super::repo::insert_asset_rows;
use super::{Db, DbRow, Pool};
use imgstow_application::model::*;
use imgstow_application::takeout::{SidecarMatch, TakeoutEffect, TakeoutItem, TakeoutSummary};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AssetId, ImportId, JobId, LibraryId, MediaFormat, MediaKind, RelativeMediaPath, StorageRootId};
use sqlx::QueryBuilder;

/// Columns of `imports` read by [`import_from_row`]; a macro, so that queries
/// stay static strings (`concat!`).
macro_rules! import_columns {
    () => {
        "id, library_id, target_root_id, source, layout, status, plan_job_id, copy_job_id, message, created_at,
         source_kind, media_root, extract_dir, archives, takeout_trashed, export_manifest, export_library"
    };
}

fn import_from_row(row: &DbRow) -> AppResult<Import> {
    let source_kind = get_enum(row, "source_kind", ImportSourceKind::parse)?;
    let takeout = (source_kind == ImportSourceKind::Takeout)
        .then(|| -> AppResult<TakeoutSummary> {
            Ok(TakeoutSummary {
                archives: ucount("archives", get(row, "archives")?)?,
                trashed: ucount("takeout_trashed", get(row, "takeout_trashed")?)?,
                ..TakeoutSummary::default()
            })
        })
        .transpose()?;
    Ok(Import {
        id: get_id(row, "id")?,
        library_id: get_id(row, "library_id")?,
        target_root_id: get_id(row, "target_root_id")?,
        source: get(row, "source")?,
        source_kind,
        takeout,
        media_root: get(row, "media_root")?,
        extract_dir: get(row, "extract_dir")?,
        export: get::<Option<String>>(row, "export_library")?
            .map(|library_name| -> AppResult<_> {
                Ok(imgstow_application::export_import::ImportedExport {
                    library_name,
                    trashed: ucount("takeout_trashed", get(row, "takeout_trashed")?)?,
                })
            })
            .transpose()?,
        export_manifest: get(row, "export_manifest")?,
        layout: get_enum(row, "layout", ImportLayout::parse)?,
        status: get_enum(row, "status", ImportStatus::parse)?,
        plan_job_id: get_opt_id(row, "plan_job_id")?,
        copy_job_id: get_opt_id(row, "copy_job_id")?,
        message: get(row, "message")?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        summary: ImportSummary::default(),
    })
}

pub async fn insert(pool: &Pool, import: &Import) -> AppResult<()> {
    let now = now();
    sqlx::query(
        "INSERT INTO imports (id, library_id, target_root_id, source, layout, status, plan_job_id, copy_job_id,
                              message, created_at, updated_at, source_kind, media_root, extract_dir, archives,
                              export_manifest, export_library)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(import.id.to_string())
    .bind(import.library_id.to_string())
    .bind(import.target_root_id.to_string())
    .bind(&import.source)
    .bind(import.layout.as_str())
    .bind(import.status.as_str())
    .bind(import.plan_job_id.map(|j| j.to_string()))
    .bind(import.copy_job_id.map(|j| j.to_string()))
    .bind(&import.message)
    .bind(ts(import.created_at))
    .bind(now)
    .bind(import.source_kind.as_str())
    .bind(&import.media_root)
    .bind(&import.extract_dir)
    .bind(count(import.takeout.as_ref().map_or(0, |t| t.archives)))
    .bind(&import.export_manifest)
    .bind(import.export.as_ref().map(|e| e.library_name.as_str()))
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn get_import(pool: &Pool, id: ImportId) -> AppResult<Option<Import>> {
    let row = sqlx::query(concat!("SELECT ", import_columns!(), " FROM imports WHERE id = $1"))
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    let Some(row) = row else { return Ok(None) };
    let mut import = import_from_row(&row)?;
    import.summary = summary(pool, id).await?;
    fill_takeout(pool, &mut import).await?;
    Ok(Some(import))
}

pub async fn list(pool: &Pool, library: LibraryId, limit: u32) -> AppResult<Vec<Import>> {
    let rows = sqlx::query(concat!(
        "SELECT ",
        import_columns!(),
        " FROM imports WHERE library_id = $1 AND status <> 'discarded' ORDER BY created_at DESC, id DESC LIMIT $2"
    ))
    .bind(library.to_string())
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut imports = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut import = import_from_row(row)?;
        import.summary = summary(pool, import.id).await?;
        fill_takeout(pool, &mut import).await?;
        imports.push(import);
    }
    Ok(imports)
}

pub async fn with_status(pool: &Pool, status: &[ImportStatus]) -> AppResult<Vec<Import>> {
    if status.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = QueryBuilder::<Db>::new(concat!("SELECT ", import_columns!(), " FROM imports WHERE status IN ("));
    let mut list = query.separated(", ");
    for s in status {
        list.push_bind(s.as_str());
    }
    query.push(") ORDER BY created_at");
    let rows = query.build().fetch_all(pool).await.map_err(db_err)?;
    rows.iter().map(import_from_row).collect()
}

pub async fn set_status(
    pool: &Pool,
    id: ImportId,
    status: ImportStatus,
    plan_job: Option<JobId>,
    copy_job: Option<JobId>,
    message: Option<&str>,
) -> AppResult<()> {
    let changed = sqlx::query(
        "UPDATE imports
            SET status = $2, plan_job_id = COALESCE($3, plan_job_id), copy_job_id = COALESCE($4, copy_job_id),
                message = $5, updated_at = $6
          WHERE id = $1",
    )
    .bind(id.to_string())
    .bind(status.as_str())
    .bind(plan_job.map(|j| j.to_string()))
    .bind(copy_job.map(|j| j.to_string()))
    .bind(message)
    .bind(now())
    .execute(pool)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::NotFound(format!("import {id}")));
    }
    Ok(())
}

pub async fn clear_items(pool: &Pool, id: ImportId) -> AppResult<()> {
    sqlx::query("DELETE FROM import_items WHERE import_id = $1")
        .bind(id.to_string())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn insert_items(pool: &Pool, id: ImportId, items: &[NewImportItem]) -> AppResult<()> {
    let id = id.to_string();
    let mut tx = super::convert::write_tx(pool).await?;
    for item in items {
        let state = match item.action {
            ImportAction::Copy => ImportItemState::Planned,
            ImportAction::Duplicate | ImportAction::Error => ImportItemState::Skipped,
        };
        sqlx::query(
            "INSERT INTO import_items
               (import_id, seq, id, source_path, format, size_bytes, modified_at_ns, sha256, capture_local, action,
                duplicate_of, target_path, target_key, renamed, state, message, sidecar_path)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
        )
        .bind(&id)
        .bind(count(item.seq))
        .bind(item.id.to_string())
        .bind(item.source_path.as_str())
        .bind(item.format.as_str())
        .bind(count(item.size_bytes))
        .bind(mtime_ns(item.modified_at))
        .bind(&item.sha256)
        .bind(&item.capture_local)
        .bind(item.action.as_str())
        .bind(item.duplicate_of.map(|a| a.to_string()))
        .bind(item.target_path.as_ref().map(RelativeMediaPath::as_str))
        .bind(item.target_path.as_ref().map(RelativeMediaPath::collision_key))
        .bind(item.renamed)
        .bind(state.as_str())
        .bind(&item.message)
        .bind(item.sidecar.as_ref().map(RelativeMediaPath::as_str))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

fn parse_path(column: &str, value: String) -> AppResult<RelativeMediaPath> {
    RelativeMediaPath::new(value.clone()).map_err(|_| corrupt(column, value))
}

fn item_from_row(row: &DbRow) -> AppResult<ImportItem> {
    Ok(ImportItem {
        seq: ucount("seq", get(row, "seq")?)?,
        source_path: get(row, "source_path")?,
        format: get_enum(row, "format", MediaFormat::parse)?,
        size_bytes: ucount("size_bytes", get(row, "size_bytes")?)?,
        capture_local: get(row, "capture_local")?,
        action: get_enum(row, "action", ImportAction::parse)?,
        duplicate_of: get_opt_id(row, "duplicate_of")?,
        target_path: get(row, "target_path")?,
        renamed: get(row, "renamed")?,
        state: get_enum(row, "state", ImportItemState::parse)?,
        message: get(row, "message")?,
        asset_id: get_opt_id(row, "asset_id")?,
    })
}

pub async fn list_items(
    pool: &Pool,
    id: ImportId,
    action: Option<ImportAction>,
    after: Option<u64>,
    limit: u32,
) -> AppResult<Vec<ImportItem>> {
    let rows = sqlx::query(
        "SELECT seq, source_path, format, size_bytes, capture_local, action, duplicate_of, target_path, renamed,
                state, message, asset_id
           FROM import_items
          WHERE import_id = $1 AND ($2 IS NULL OR action = $2) AND seq > $3
          ORDER BY seq LIMIT $4",
    )
    .bind(id.to_string())
    .bind(action.map(ImportAction::as_str))
    .bind(after.map_or(-1, count))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(item_from_row).collect()
}

pub async fn pending_items(pool: &Pool, id: ImportId, after: Option<u64>, limit: u32) -> AppResult<Vec<JournalItem>> {
    let rows = sqlx::query(
        "SELECT seq, id, source_path, format, size_bytes, sha256, target_path, state, sidecar_path
           FROM import_items
          WHERE import_id = $1 AND action = 'copy' AND state IN ('planned', 'staged', 'published') AND seq > $2
          ORDER BY seq LIMIT $3",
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
            Ok(JournalItem {
                seq: ucount("seq", get(row, "seq")?)?,
                id: staging.parse().map_err(|_| corrupt("import_items.id", &staging))?,
                source_path: parse_path("source_path", get(row, "source_path")?)?,
                format: get_enum(row, "format", MediaFormat::parse)?,
                size_bytes: ucount("size_bytes", get(row, "size_bytes")?)?,
                sha256: get(row, "sha256")?,
                target_path: parse_path("target_path", get(row, "target_path")?)?,
                state: get_enum(row, "state", ImportItemState::parse)?,
                sidecar: get::<Option<String>>(row, "sidecar_path")?
                    .map(|p| parse_path("sidecar_path", p))
                    .transpose()?,
            })
        })
        .collect()
}

pub async fn set_item_state(
    pool: &Pool,
    id: ImportId,
    seq: u64,
    state: ImportItemState,
    message: Option<&str>,
) -> AppResult<()> {
    sqlx::query("UPDATE import_items SET state = $3, message = $4 WHERE import_id = $1 AND seq = $2")
        .bind(id.to_string())
        .bind(count(seq))
        .bind(state.as_str())
        .bind(message)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn retarget(pool: &Pool, id: ImportId, seq: u64, target: &RelativeMediaPath) -> AppResult<()> {
    sqlx::query(
        "UPDATE import_items SET target_path = $3, target_key = $4, renamed = TRUE
          WHERE import_id = $1 AND seq = $2 AND state = 'planned'",
    )
    .bind(id.to_string())
    .bind(count(seq))
    .bind(target.as_str())
    .bind(target.collision_key())
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn skip(pool: &Pool, id: ImportId, seq: u64, duplicate_of: AssetId) -> AppResult<()> {
    sqlx::query(
        "UPDATE import_items SET action = 'duplicate', duplicate_of = $3, state = 'skipped'
          WHERE import_id = $1 AND seq = $2 AND state = 'planned'",
    )
    .bind(id.to_string())
    .bind(count(seq))
    .bind(duplicate_of.to_string())
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn commit_item(
    pool: &Pool,
    id: ImportId,
    seq: u64,
    asset: &NewAsset,
    location: &NewLocation,
    job: JobId,
) -> AppResult<()> {
    let mut tx = super::convert::write_tx(pool).await?;
    let changed = sqlx::query(
        "UPDATE import_items SET state = 'committed', asset_id = $3, message = NULL
          WHERE import_id = $1 AND seq = $2 AND state = 'published'",
    )
    .bind(id.to_string())
    .bind(count(seq))
    .bind(asset.id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::Conflict(format!(
            "import item {seq} is not waiting for its catalog entry"
        )));
    }
    insert_asset_rows(&mut tx, asset, location, job).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

pub async fn summary(pool: &Pool, id: ImportId) -> AppResult<ImportSummary> {
    let id = id.to_string();
    let rows: Vec<(String, String, String, bool, i64, i64)> = sqlx::query_as(
        "SELECT format, action, state, renamed, COUNT(*), CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT)
           FROM import_items WHERE import_id = $1
          GROUP BY format, action, state, renamed",
    )
    .bind(&id)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut s = ImportSummary::default();
    let mut formats: Vec<FormatCount> = Vec::new();
    for (format, action, state, renamed, n, bytes) in rows {
        let n = ucount("count", n)?;
        let bytes = ucount("size_bytes", bytes)?;
        let format = MediaFormat::parse(&format).ok_or_else(|| corrupt("format", &format))?;
        let action = ImportAction::parse(&action).ok_or_else(|| corrupt("action", &action))?;
        let state = ImportItemState::parse(&state).ok_or_else(|| corrupt("state", &state))?;
        s.files += n;
        s.bytes += bytes;
        match format.kind() {
            MediaKind::Image => s.photos += n,
            MediaKind::Raw => s.raws += n,
            MediaKind::Video => s.videos += n,
        }
        match action {
            ImportAction::Copy => {
                s.to_copy += n;
                s.copy_bytes += bytes;
                if renamed {
                    s.renamed += n;
                }
            }
            ImportAction::Duplicate => s.duplicates += n,
            ImportAction::Error => s.unreadable += n,
        }
        match state {
            ImportItemState::Committed => s.committed += n,
            ImportItemState::Failed => s.failed += n,
            _ => {}
        }
        match formats.iter_mut().find(|f| f.format == format) {
            Some(f) => f.count += n,
            None => formats.push(FormatCount { format, count: n }),
        }
    }
    formats.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.format.as_str().cmp(b.format.as_str()))
    });
    s.formats = formats;
    let sidecars: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM import_items WHERE import_id = $1 AND action = 'copy' AND sidecar_path IS NOT NULL",
    )
    .bind(&id)
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    s.sidecars = ucount("sidecars", sidecars)?;
    Ok(s)
}

pub async fn asset_with_content(pool: &Pool, library: LibraryId, sha256: &str) -> AppResult<Option<AssetId>> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT a.id FROM asset_locations l JOIN assets a ON a.id = l.asset_id
          WHERE l.content_sha256 = $1 AND a.library_id = $2
          ORDER BY a.trashed_at IS NOT NULL, a.id LIMIT 1",
    )
    .bind(sha256)
    .bind(library.to_string())
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    id.map(|raw| raw.parse().map_err(|_| corrupt("assets.id", raw)))
        .transpose()
}

pub async fn target_taken(
    pool: &Pool,
    root: StorageRootId,
    path: &RelativeMediaPath,
    except: Option<ImportId>,
) -> AppResult<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM asset_locations WHERE storage_root_id = $1 AND collision_key = $2)
             OR EXISTS (SELECT 1 FROM import_items i JOIN imports m ON m.id = i.import_id
                         WHERE i.target_key = $2 AND i.action = 'copy'
                           AND i.state IN ('planned', 'staged', 'published')
                           AND m.target_root_id = $1 AND m.status <> 'discarded'
                           AND ($3 IS NULL OR m.id <> $3))
             OR EXISTS (SELECT 1 FROM transfer_items i JOIN transfers t ON t.id = i.transfer_id
                         WHERE i.target_key = $2 AND i.state IN ('planned', 'staged', 'published')
                           AND t.target_root_id = $1 AND t.status IN ('planned', 'copying'))",
    )
    .bind(root.to_string())
    .bind(path.collision_key())
    .bind(except.map(|e| e.to_string()))
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

// ----- Google Takeout (ADR 0051) ----------------------------------------------------

/// Fills the counts of a Takeout import from its stored sidecar results.
async fn fill_takeout(pool: &Pool, import: &mut Import) -> AppResult<()> {
    let Some(takeout) = import.takeout.as_mut() else {
        return Ok(());
    };
    let row = sqlx::query(
        "SELECT COALESCE(SUM(CASE WHEN sidecar_state = 'found' THEN 1 ELSE 0 END), 0) AS found,
                COALESCE(SUM(CASE WHEN sidecar_state = 'missing' THEN 1 ELSE 0 END), 0) AS missing,
                COALESCE(SUM(CASE WHEN sidecar_state = 'ambiguous' THEN 1 ELSE 0 END), 0) AS ambiguous,
                COUNT(DISTINCT album) AS albums,
                (SELECT COUNT(DISTINCT i.sha256)
                   FROM import_takeout f JOIN import_items i ON i.import_id = f.import_id AND i.seq = f.seq
                  WHERE f.import_id = $1 AND f.favorite = TRUE) AS favorites
           FROM import_takeout WHERE import_id = $1",
    )
    .bind(import.id.to_string())
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    takeout.with_sidecar = ucount("found", get(&row, "found")?)?;
    takeout.without_sidecar = ucount("missing", get(&row, "missing")?)?;
    takeout.ambiguous = ucount("ambiguous", get(&row, "ambiguous")?)?;
    takeout.albums = ucount("albums", get(&row, "albums")?)?;
    takeout.favorites = ucount("favorites", get(&row, "favorites")?)?;
    Ok(())
}

pub async fn set_media_root(pool: &Pool, id: ImportId, root: &str) -> AppResult<()> {
    sqlx::query("UPDATE imports SET media_root = $2, updated_at = $3 WHERE id = $1")
        .bind(id.to_string())
        .bind(root)
        .bind(now())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn set_trashed(pool: &Pool, id: ImportId, trashed: u64) -> AppResult<()> {
    sqlx::query("UPDATE imports SET takeout_trashed = $2, updated_at = $3 WHERE id = $1")
        .bind(id.to_string())
        .bind(count(trashed))
        .bind(now())
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub async fn insert_takeout(pool: &Pool, id: ImportId, items: &[TakeoutItem]) -> AppResult<()> {
    if items.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await.map_err(db_err)?;
    for item in items {
        let (state, sidecar) = match &item.sidecar {
            SidecarMatch::Found(name) => ("found", Some(name.clone())),
            SidecarMatch::Missing => ("missing", None),
            SidecarMatch::Ambiguous(names) => ("ambiguous", Some(names.join("\n"))),
        };
        sqlx::query(
            "INSERT INTO import_takeout
               (import_id, seq, sidecar_state, sidecar, taken_at, latitude, longitude, description, favorite, album)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (import_id, seq) DO UPDATE
                SET sidecar_state = excluded.sidecar_state, sidecar = excluded.sidecar,
                    taken_at = excluded.taken_at, latitude = excluded.latitude, longitude = excluded.longitude,
                    description = excluded.description, favorite = excluded.favorite, album = excluded.album",
        )
        .bind(id.to_string())
        .bind(count(item.seq))
        .bind(state)
        .bind(sidecar)
        .bind(item.taken_at)
        .bind(item.gps.map(|g| g.0))
        .bind(item.gps.map(|g| g.1))
        .bind(&item.description)
        .bind(item.favorite)
        .bind(&item.album)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)
}

pub async fn takeout_item(pool: &Pool, id: ImportId, seq: u64) -> AppResult<Option<TakeoutItem>> {
    let row = sqlx::query("SELECT * FROM import_takeout WHERE import_id = $1 AND seq = $2")
        .bind(id.to_string())
        .bind(count(seq))
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    let Some(row) = row else { return Ok(None) };
    let sidecar: Option<String> = get(&row, "sidecar")?;
    let state: String = get(&row, "sidecar_state")?;
    let sidecar = match state.as_str() {
        "found" => SidecarMatch::Found(sidecar.unwrap_or_default()),
        "ambiguous" => SidecarMatch::Ambiguous(sidecar.unwrap_or_default().lines().map(str::to_owned).collect()),
        _ => SidecarMatch::Missing,
    };
    let lat: Option<f64> = get(&row, "latitude")?;
    let lon: Option<f64> = get(&row, "longitude")?;
    Ok(Some(TakeoutItem {
        seq,
        sidecar,
        taken_at: get(&row, "taken_at")?,
        gps: lat.zip(lon),
        description: get(&row, "description")?,
        favorite: get(&row, "favorite")?,
        album: get(&row, "album")?,
    }))
}

/// Favourites and album folders of the planned media, by content.
pub async fn takeout_effects(pool: &Pool, id: ImportId) -> AppResult<Vec<TakeoutEffect>> {
    let rows = sqlx::query(
        "SELECT i.sha256, t.favorite, t.album
           FROM import_takeout t JOIN import_items i ON i.import_id = t.import_id AND i.seq = t.seq
          WHERE t.import_id = $1 AND i.sha256 IS NOT NULL AND (t.favorite = TRUE OR t.album IS NOT NULL)
            -- Only media this import added: marks and albums of media that
            -- were in the library before stay as they are.
            AND i.sha256 IN (SELECT sha256 FROM import_items
                              WHERE import_id = $1 AND action = 'copy' AND state = 'committed')
          ORDER BY t.seq",
    )
    .bind(id.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter()
        .map(|row| {
            Ok(TakeoutEffect {
                sha256: get(row, "sha256")?,
                favorite: get(row, "favorite")?,
                album: get(row, "album")?,
            })
        })
        .collect()
}
