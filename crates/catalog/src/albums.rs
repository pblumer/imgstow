//! Albums and album folders (LIB-03.1) with optimistic concurrency (CAT-06).

use crate::convert::*;
use imgstow_application::model::{Album, AlbumItemsResult, AlbumKind, AlbumReorder, AlbumUpdate};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AlbumId, AlbumName, AssetId, LibraryId, MAX_ALBUM_DEPTH};
use sqlx::sqlite::SqliteRow;
use sqlx::{Sqlite, SqlitePool, Transaction};

macro_rules! album_select {
    () => {
        "SELECT al.*, (SELECT COUNT(*) FROM album_items i WHERE i.album_id = al.id
            AND i.asset_id NOT IN (SELECT x.id FROM assets x WHERE x.library_id = al.library_id
              AND x.trashed_at IS NOT NULL)) AS n,
            (SELECT i.asset_id FROM album_items i JOIN assets x ON x.id = i.asset_id
              WHERE i.album_id = al.id AND i.asset_id = al.cover_asset_id AND x.trashed_at IS NULL) AS chosen,
            (SELECT i.asset_id FROM album_items i JOIN assets x ON x.id = i.asset_id
              WHERE i.album_id = al.id AND x.trashed_at IS NULL
              ORDER BY i.position, i.asset_id LIMIT 1) AS first
          FROM albums al "
    };
}

fn album_from_row(row: &SqliteRow) -> AppResult<Album> {
    let chosen: Option<AssetId> = get_opt_id(row, "chosen")?;
    let first: Option<AssetId> = get_opt_id(row, "first")?;
    Ok(Album {
        cover_id: chosen.or(first),
        cover_chosen: chosen.is_some(),
        id: get_id(row, "id")?,
        library_id: get_id(row, "library_id")?,
        parent_id: get_opt_id(row, "parent_id")?,
        kind: get_enum(row, "kind", AlbumKind::parse)?,
        name: get(row, "name")?,
        revision: ucount("revision", get(row, "revision")?)?,
        count: ucount("n", get(row, "n")?)?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        updated_at: parse_ts("updated_at", &get::<String>(row, "updated_at")?)?,
    })
}

fn name_taken(err: sqlx::Error) -> AppError {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AppError::Conflict("an album or folder with this name already exists here".into())
        }
        _ => db_err(err),
    }
}

pub async fn list(pool: &SqlitePool, library: LibraryId) -> AppResult<Vec<Album>> {
    let rows = sqlx::query(concat!(
        album_select!(),
        "WHERE al.library_id = ?1 ORDER BY al.name_key, al.id"
    ))
    .bind(library.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(album_from_row).collect()
}

pub async fn get_album(pool: &SqlitePool, id: AlbumId) -> AppResult<Option<Album>> {
    let row = sqlx::query(concat!(album_select!(), "WHERE al.id = ?1"))
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(album_from_row).transpose()
}

/// Levels from the top down to `id` (1 for a top-level album) and whether
/// `id` itself or one of its folders is `needle`.
async fn chain(tx: &mut Transaction<'_, Sqlite>, id: AlbumId, needle: AlbumId) -> AppResult<(usize, bool)> {
    let ids: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE up(id, parent_id, depth) AS (
             SELECT id, parent_id, 1 FROM albums WHERE id = ?1
             UNION ALL
             SELECT a.id, a.parent_id, up.depth + 1 FROM albums a JOIN up ON a.id = up.parent_id
              WHERE up.depth <= ?2)
         SELECT id FROM up",
    )
    .bind(id.to_string())
    .bind(i64::try_from(MAX_ALBUM_DEPTH).unwrap_or(i64::MAX) + 1)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_err)?;
    let needle = needle.to_string();
    Ok((ids.len(), ids.contains(&needle)))
}

/// Levels below `id` (0 when it has no children).
async fn height(tx: &mut Transaction<'_, Sqlite>, id: AlbumId) -> AppResult<usize> {
    let h: i64 = sqlx::query_scalar(
        "WITH RECURSIVE down(id, depth) AS (
             SELECT ?1, 0
             UNION ALL
             SELECT a.id, down.depth + 1 FROM albums a JOIN down ON a.parent_id = down.id
              WHERE down.depth <= ?2)
         SELECT MAX(depth) FROM down",
    )
    .bind(id.to_string())
    .bind(i64::try_from(MAX_ALBUM_DEPTH).unwrap_or(i64::MAX) + 1)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(usize::try_from(h).unwrap_or(usize::MAX))
}

/// Checks that `parent` is a folder of `library` and returns its level.
async fn check_parent(tx: &mut Transaction<'_, Sqlite>, library: LibraryId, parent: AlbumId) -> AppResult<()> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT library_id, kind FROM albums WHERE id = ?1")
        .bind(parent.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_err)?;
    match row {
        Some((lib, kind)) if lib == library.to_string() => {
            if kind != AlbumKind::Folder.as_str() {
                return Err(AppError::InvalidInput(
                    "albums can only be placed in album folders".into(),
                ));
            }
            Ok(())
        }
        _ => Err(AppError::NotFound(format!("album folder {parent}"))),
    }
}

fn too_deep() -> AppError {
    AppError::InvalidInput(format!(
        "album folders may be nested at most {MAX_ALBUM_DEPTH} levels deep"
    ))
}

pub async fn insert(
    pool: &SqlitePool,
    library: LibraryId,
    parent: Option<AlbumId>,
    kind: AlbumKind,
    name: &AlbumName,
) -> AppResult<AlbumId> {
    let id = AlbumId::new();
    let now = now();
    let mut tx = crate::convert::write_tx(pool).await?;
    if let Some(parent) = parent {
        check_parent(&mut tx, library, parent).await?;
        if chain(&mut tx, parent, id).await?.0 + 1 > MAX_ALBUM_DEPTH {
            return Err(too_deep());
        }
    }
    sqlx::query(
        "INSERT INTO albums (id, library_id, parent_id, kind, name, name_key, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
    )
    .bind(id.to_string())
    .bind(library.to_string())
    .bind(parent.map(|p| p.to_string()))
    .bind(kind.as_str())
    .bind(name.as_str())
    .bind(name.key())
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    tx.commit().await.map_err(db_err)?;
    Ok(id)
}

async fn is_member(tx: &mut Transaction<'_, Sqlite>, album: AlbumId, asset: AssetId) -> AppResult<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM album_items WHERE album_id = ?1 AND asset_id = ?2)")
        .bind(album.to_string())
        .bind(asset.to_string())
        .fetch_one(&mut **tx)
        .await
        .map_err(db_err)
}

/// Reads the library and revision of an album and compares the revision.
async fn current(tx: &mut Transaction<'_, Sqlite>, id: AlbumId, revision: u64) -> AppResult<(LibraryId, AlbumKind)> {
    let row: Option<(String, String, i64)> =
        sqlx::query_as("SELECT library_id, kind, revision FROM albums WHERE id = ?1")
            .bind(id.to_string())
            .fetch_optional(&mut **tx)
            .await
            .map_err(db_err)?;
    let Some((library, kind, current)) = row else {
        return Err(AppError::NotFound(format!("album {id}")));
    };
    if u64::try_from(current).ok() != Some(revision) {
        return Err(AppError::Conflict(
            "the album was changed elsewhere in the meantime; reload and try again".into(),
        ));
    }
    let library = library.parse().map_err(|_| corrupt("library_id", &library))?;
    let kind = AlbumKind::parse(&kind).ok_or_else(|| corrupt("kind", &kind))?;
    Ok((library, kind))
}

pub async fn update(pool: &SqlitePool, id: AlbumId, update: &AlbumUpdate) -> AppResult<()> {
    let now = now();
    let mut tx = crate::convert::write_tx(pool).await?;
    let (library, kind) = current(&mut tx, id, update.revision).await?;
    if let Some(Some(cover)) = update.cover {
        if kind != AlbumKind::Album {
            return Err(AppError::InvalidInput("album folders have no cover".into()));
        }
        if !is_member(&mut tx, id, cover).await? {
            return Err(AppError::InvalidInput("the cover must be a medium of the album".into()));
        }
    }
    if let Some(Some(parent)) = update.parent {
        check_parent(&mut tx, library, parent).await?;
        let (levels, inside) = chain(&mut tx, parent, id).await?;
        if inside {
            return Err(AppError::InvalidInput("a folder cannot be moved into itself".into()));
        }
        if levels + 1 + height(&mut tx, id).await? > MAX_ALBUM_DEPTH {
            return Err(too_deep());
        }
    }
    let mut query = sqlx::QueryBuilder::<Sqlite>::new("UPDATE albums SET revision = revision + 1, updated_at = ");
    query.push_bind(now);
    if let Some(name) = &update.name {
        query.push(", name = ");
        query.push_bind(name.as_str().to_owned());
        query.push(", name_key = ");
        query.push_bind(name.key());
    }
    if let Some(parent) = update.parent {
        query.push(", parent_id = ");
        query.push_bind(parent.map(|p| p.to_string()));
    }
    if let Some(cover) = update.cover {
        query.push(", cover_asset_id = ");
        query.push_bind(cover.map(|c| c.to_string()));
    }
    query.push(" WHERE id = ");
    query.push_bind(id.to_string());
    query.build().execute(&mut *tx).await.map_err(name_taken)?;
    tx.commit().await.map_err(db_err)
}

pub async fn delete(pool: &SqlitePool, id: AlbumId, revision: u64) -> AppResult<()> {
    let mut tx = crate::convert::write_tx(pool).await?;
    let (_, kind) = current(&mut tx, id, revision).await?;
    if kind == AlbumKind::Folder {
        let children: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM albums WHERE parent_id = ?1")
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        if children > 0 {
            return Err(AppError::Conflict(
                "the folder is not empty; move or delete its albums first".into(),
            ));
        }
    }
    for sql in [
        "DELETE FROM album_items WHERE album_id = ?1",
        "DELETE FROM albums WHERE id = ?1",
    ] {
        sqlx::query(sql)
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)
}

/// Adds and removes media of an album in one transaction. Media of other
/// libraries count as missing, like unknown ones.
pub async fn change_items(
    pool: &SqlitePool,
    library: LibraryId,
    album: AlbumId,
    add: &[AssetId],
    remove: &[AssetId],
) -> AppResult<AlbumItemsResult> {
    let now = now();
    let library_id = library.to_string();
    let album_id = album.to_string();
    let mut result = AlbumItemsResult::default();
    let mut tx = crate::convert::write_tx(pool).await?;
    let mut next: i64 =
        sqlx::query_scalar("SELECT coalesce(MAX(position), 0) + 1 FROM album_items WHERE album_id = ?1")
            .bind(&album_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
    for asset in add {
        let id = asset.to_string();
        let inserted = sqlx::query(
            "INSERT INTO album_items (album_id, asset_id, added_at, position)
             SELECT ?1, a.id, ?2, ?5 FROM assets a WHERE a.id = ?3 AND a.library_id = ?4
             ON CONFLICT (album_id, asset_id) DO NOTHING",
        )
        .bind(&album_id)
        .bind(&now)
        .bind(&id)
        .bind(&library_id)
        .bind(next)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?
        .rows_affected();
        if inserted > 0 {
            result.added += 1;
            next += 1;
            continue;
        }
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM assets WHERE id = ?1 AND library_id = ?2)")
            .bind(&id)
            .bind(&library_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        if !exists {
            result.missing.push(*asset);
        }
    }
    for asset in remove {
        result.removed += sqlx::query("DELETE FROM album_items WHERE album_id = ?1 AND asset_id = ?2")
            .bind(&album_id)
            .bind(asset.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?
            .rows_affected();
        // A removed medium is no longer the cover, even if it is added again.
        sqlx::query("UPDATE albums SET cover_asset_id = NULL WHERE id = ?1 AND cover_asset_id = ?2")
            .bind(&album_id)
            .bind(asset.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    if result.added > 0 || result.removed > 0 {
        sqlx::query("UPDATE albums SET updated_at = ?1 WHERE id = ?2")
            .bind(&now)
            .bind(&album_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(result)
}

/// Moves media of an album to a new place in its manual order. Media not in
/// the album are skipped; returns how many were moved. The anchor (`before`)
/// must be in the album and not among the media moved.
pub async fn reorder(pool: &SqlitePool, id: AlbumId, change: &AlbumReorder) -> AppResult<u64> {
    let mut tx = crate::convert::write_tx(pool).await?;
    let (_, kind) = current(&mut tx, id, change.revision).await?;
    if kind != AlbumKind::Album {
        return Err(AppError::InvalidInput("album folders have no order of media".into()));
    }
    let album_id = id.to_string();
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT asset_id, position FROM album_items WHERE album_id = ?1 ORDER BY position, asset_id")
            .bind(&album_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
    let members: std::collections::HashSet<&str> = rows.iter().map(|(a, _)| a.as_str()).collect();
    let moving: Vec<String> = change
        .items
        .iter()
        .map(ToString::to_string)
        .filter(|a| members.contains(a.as_str()))
        .collect();
    let moving_set: std::collections::HashSet<&str> = moving.iter().map(String::as_str).collect();
    let anchor = change.before.map(|b| b.to_string());
    if let Some(anchor) = &anchor {
        if !members.contains(anchor.as_str()) {
            return Err(AppError::InvalidInput("the target medium is not in the album".into()));
        }
        if moving_set.contains(anchor.as_str()) {
            return Err(AppError::InvalidInput(
                "the target medium cannot be moved itself".into(),
            ));
        }
    }
    let mut order: Vec<&str> = Vec::with_capacity(rows.len());
    for (asset, _) in &rows {
        if moving_set.contains(asset.as_str()) {
            continue;
        }
        if anchor.as_deref() == Some(asset.as_str()) {
            order.extend(moving.iter().map(String::as_str));
        }
        order.push(asset);
    }
    if anchor.is_none() {
        order.extend(moving.iter().map(String::as_str));
    }
    // Dense positions from 1; only rows whose position changes are written.
    let old: std::collections::HashMap<&str, i64> = rows.iter().map(|(a, p)| (a.as_str(), *p)).collect();
    for (i, asset) in order.iter().enumerate() {
        let position = i64::try_from(i).unwrap_or(i64::MAX) + 1;
        if old.get(asset) != Some(&position) {
            sqlx::query("UPDATE album_items SET position = ?1 WHERE album_id = ?2 AND asset_id = ?3")
                .bind(position)
                .bind(&album_id)
                .bind(*asset)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
    }
    sqlx::query("UPDATE albums SET revision = revision + 1, updated_at = ?1 WHERE id = ?2")
        .bind(now())
        .bind(&album_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(moving.len() as u64)
}

pub async fn orders(
    pool: &SqlitePool,
    library: LibraryId,
    include_trashed: bool,
) -> AppResult<std::collections::HashMap<AlbumId, Vec<AssetId>>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT i.album_id, i.asset_id FROM albums b
           JOIN album_items i ON i.album_id = b.id
           JOIN assets a ON a.id = i.asset_id
          WHERE b.library_id = ?1 AND (?2 OR a.trashed_at IS NULL)
          ORDER BY i.album_id, i.position, i.asset_id",
    )
    .bind(library.to_string())
    .bind(include_trashed)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut out: std::collections::HashMap<AlbumId, Vec<AssetId>> = std::collections::HashMap::new();
    for (album, asset) in rows {
        let album = album.parse().map_err(|_| corrupt("album_items.album_id", &album))?;
        let asset = asset.parse().map_err(|_| corrupt("album_items.asset_id", &asset))?;
        out.entry(album).or_default().push(asset);
    }
    Ok(out)
}

pub async fn albums_of(pool: &SqlitePool, asset: AssetId) -> AppResult<Vec<AlbumId>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT album_id FROM album_items WHERE asset_id = ?1")
        .bind(asset.to_string())
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    ids.iter()
        .map(|id| id.parse().map_err(|_| corrupt("album_id", id)))
        .collect()
}
