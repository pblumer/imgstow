//! Smart albums (LIB-03.2): stored rules with optimistic concurrency (CAT-06),
//! and the value lists (facets) offered for their criteria.

use crate::convert::*;
use imgstow_application::model::{
    CameraCount, Facets, FormatCount, ImportSourceCount, SmartAlbum, SmartAlbumUpdate, SmartRule, ValueCount,
};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AlbumName, LibraryId, MediaFormat, SmartAlbumId};
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteRow;

fn from_row(row: &SqliteRow) -> AppResult<SmartAlbum> {
    let rule: String = get(row, "rule")?;
    Ok(SmartAlbum {
        id: get_id(row, "id")?,
        library_id: get_id(row, "library_id")?,
        name: get(row, "name")?,
        rule: serde_json::from_str(&rule).map_err(|_| corrupt("rule", "unreadable rule"))?,
        revision: ucount("revision", get(row, "revision")?)?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        updated_at: parse_ts("updated_at", &get::<String>(row, "updated_at")?)?,
    })
}

fn to_json(rule: &SmartRule) -> AppResult<String> {
    serde_json::to_string(rule).map_err(|e| AppError::Internal(format!("rule: {e}")))
}

fn name_taken(err: sqlx::Error) -> AppError {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AppError::Conflict("a smart album with this name already exists".into())
        }
        _ => db_err(err),
    }
}

fn stale() -> AppError {
    AppError::Conflict("the smart album was changed elsewhere in the meantime; reload and try again".into())
}

pub async fn list(pool: &SqlitePool, library: LibraryId) -> AppResult<Vec<SmartAlbum>> {
    let rows = sqlx::query("SELECT * FROM smart_albums WHERE library_id = ?1 ORDER BY name_key, id")
        .bind(library.to_string())
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter().map(from_row).collect()
}

pub async fn get_smart(pool: &SqlitePool, id: SmartAlbumId) -> AppResult<Option<SmartAlbum>> {
    let row = sqlx::query("SELECT * FROM smart_albums WHERE id = ?1")
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(from_row).transpose()
}

pub async fn insert(
    pool: &SqlitePool,
    library: LibraryId,
    name: &AlbumName,
    rule: &SmartRule,
) -> AppResult<SmartAlbumId> {
    let id = SmartAlbumId::new();
    sqlx::query(
        "INSERT INTO smart_albums (id, library_id, name, name_key, rule, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
    )
    .bind(id.to_string())
    .bind(library.to_string())
    .bind(name.as_str())
    .bind(name.key())
    .bind(to_json(rule)?)
    .bind(now())
    .execute(pool)
    .await
    .map_err(name_taken)?;
    Ok(id)
}

/// Applies the update only if the revision still matches (compare and set).
pub async fn update(pool: &SqlitePool, id: SmartAlbumId, update: &SmartAlbumUpdate) -> AppResult<()> {
    let mut query =
        sqlx::QueryBuilder::<sqlx::Sqlite>::new("UPDATE smart_albums SET revision = revision + 1, updated_at = ");
    query.push_bind(now());
    if let Some(name) = &update.name {
        query.push(", name = ");
        query.push_bind(name.as_str().to_owned());
        query.push(", name_key = ");
        query.push_bind(name.key());
    }
    if let Some(rule) = &update.rule {
        query.push(", rule = ");
        query.push_bind(to_json(rule)?);
    }
    query.push(" WHERE id = ");
    query.push_bind(id.to_string());
    query.push(" AND revision = ");
    query.push_bind(count(update.revision));
    let changed = query.build().execute(pool).await.map_err(name_taken)?.rows_affected();
    if changed == 0 {
        return Err(missing_or_stale(pool, id).await);
    }
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: SmartAlbumId, revision: u64) -> AppResult<()> {
    let changed = sqlx::query("DELETE FROM smart_albums WHERE id = ?1 AND revision = ?2")
        .bind(id.to_string())
        .bind(count(revision))
        .execute(pool)
        .await
        .map_err(db_err)?
        .rows_affected();
    if changed == 0 {
        return Err(missing_or_stale(pool, id).await);
    }
    Ok(())
}

async fn missing_or_stale(pool: &SqlitePool, id: SmartAlbumId) -> AppError {
    match get_smart(pool, id).await {
        Ok(Some(_)) => stale(),
        Ok(None) => AppError::NotFound(format!("smart album {id}")),
        Err(err) => err,
    }
}

pub async fn facets(pool: &SqlitePool, library: LibraryId, limit: u32) -> AppResult<Facets> {
    let library = library.to_string();
    let limit = i64::from(limit);
    // The most frequent make per model (a model name rarely occurs under two makes).
    let cameras: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT camera_model, MAX(camera_make), COUNT(*) AS n FROM assets
          WHERE library_id = ?1 AND camera_model IS NOT NULL AND trashed_at IS NULL
          GROUP BY camera_model ORDER BY n DESC, camera_model LIMIT ?2",
    )
    .bind(&library)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let lenses: Vec<(String, i64)> = sqlx::query_as(
        "SELECT lens_model, COUNT(*) AS n FROM assets
          WHERE library_id = ?1 AND lens_model IS NOT NULL AND trashed_at IS NULL
          GROUP BY lens_model ORDER BY n DESC, lens_model LIMIT ?2",
    )
    .bind(&library)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let formats: Vec<(String, i64)> = sqlx::query_as(
        "SELECT format, COUNT(*) AS n FROM assets WHERE library_id = ?1 AND trashed_at IS NULL
          GROUP BY format ORDER BY n DESC, format LIMIT ?2",
    )
    .bind(&library)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    // Media still in the library (outside the trash) per import source.
    let sources: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT im.source, COUNT(DISTINCT a.id) AS n, MAX(im.created_at) AS last FROM imports im
           JOIN import_items ii ON ii.import_id = im.id AND ii.state = 'committed'
           JOIN assets a ON a.id = ii.asset_id AND a.trashed_at IS NULL
          WHERE im.library_id = ?1
          GROUP BY im.source ORDER BY last DESC, im.source LIMIT ?2",
    )
    .bind(&library)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    Ok(Facets {
        import_sources: sources
            .into_iter()
            .map(|(source, n, last)| {
                Ok(ImportSourceCount {
                    source,
                    count: ucount("n", n)?,
                    last_imported_at: parse_ts("created_at", &last)?,
                })
            })
            .collect::<AppResult<_>>()?,
        cameras: cameras
            .into_iter()
            .map(|(model, make, n)| {
                Ok(CameraCount {
                    make,
                    model,
                    count: ucount("n", n)?,
                })
            })
            .collect::<AppResult<_>>()?,
        lenses: lenses
            .into_iter()
            .map(|(value, n)| {
                Ok(ValueCount {
                    value,
                    count: ucount("n", n)?,
                })
            })
            .collect::<AppResult<_>>()?,
        formats: formats
            .into_iter()
            .map(|(format, n)| {
                Ok(FormatCount {
                    format: MediaFormat::parse(&format).ok_or_else(|| corrupt("format", &format))?,
                    count: ucount("n", n)?,
                })
            })
            .collect::<AppResult<_>>()?,
    })
}
