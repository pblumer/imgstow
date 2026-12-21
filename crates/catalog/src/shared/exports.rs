//! Metadata exports (LIB-04.4): their records, and the media of a library read
//! in id order with tags, albums and locations, one page per query.

use super::convert::*;
use super::{DbRow, Pool};
use imgstow_application::model::*;
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AlbumId, AssetId, CaptureTimeSource, ExportId, Flag, LibraryId, MediaFormat, MediaKind};

macro_rules! export_columns {
    () => {
        "id, library_id, job_id, kind, parent, folder, status, include_trashed, include_originals, assets, files, bytes, message,
         created_at, finished_at"
    };
}

fn export_from_row(row: &DbRow) -> AppResult<Export> {
    let c = |column: &str| -> AppResult<u64> { ucount(column, get(row, column)?) };
    Ok(Export {
        id: get_id(row, "id")?,
        library_id: get_id(row, "library_id")?,
        job_id: get_id(row, "job_id")?,
        kind: get_enum(row, "kind", ExportKind::parse)?,
        parent: get(row, "parent")?,
        folder: get(row, "folder")?,
        status: get_enum(row, "status", ExportStatus::parse)?,
        include_trashed: get::<bool>(row, "include_trashed")?,
        include_originals: get::<bool>(row, "include_originals")?,
        assets: c("assets")?,
        files: c("files")?,
        bytes: c("bytes")?,
        message: get(row, "message")?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        finished_at: get::<Option<String>>(row, "finished_at")?
            .map(|t| parse_ts("finished_at", &t))
            .transpose()?,
    })
}

pub async fn insert(pool: &Pool, export: &Export) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO exports (id, library_id, job_id, parent, folder, status, include_trashed, include_originals,
                              assets, files, bytes, message, created_at, finished_at, kind)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, NULL, $14)",
    )
    .bind(export.id.to_string())
    .bind(export.library_id.to_string())
    .bind(export.job_id.to_string())
    .bind(&export.parent)
    .bind(&export.folder)
    .bind(export.status.as_str())
    .bind(export.include_trashed)
    .bind(export.include_originals)
    .bind(count(export.assets))
    .bind(count(export.files))
    .bind(count(export.bytes))
    .bind(&export.message)
    .bind(ts(export.created_at))
    .bind(export.kind.as_str())
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn get_one(pool: &Pool, id: ExportId) -> AppResult<Option<Export>> {
    sqlx::query(concat!("SELECT ", export_columns!(), " FROM exports WHERE id = $1"))
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?
        .as_ref()
        .map(export_from_row)
        .transpose()
}

pub async fn list(pool: &Pool, library: LibraryId, limit: u32) -> AppResult<Vec<Export>> {
    sqlx::query(concat!(
        "SELECT ",
        export_columns!(),
        " FROM exports WHERE library_id = $1 ORDER BY created_at DESC, id DESC LIMIT $2"
    ))
    .bind(library.to_string())
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?
    .iter()
    .map(export_from_row)
    .collect()
}

pub async fn with_status(pool: &Pool, status: ExportStatus) -> AppResult<Vec<Export>> {
    sqlx::query(concat!(
        "SELECT ",
        export_columns!(),
        " FROM exports WHERE status = $1 ORDER BY id"
    ))
    .bind(status.as_str())
    .fetch_all(pool)
    .await
    .map_err(db_err)?
    .iter()
    .map(export_from_row)
    .collect()
}

pub async fn update(pool: &Pool, export: &Export) -> AppResult<()> {
    let done = export.status != ExportStatus::Running;
    let result = sqlx::query(
        "UPDATE exports SET status = $2, folder = $3, assets = $4, files = $5, bytes = $6, message = $7,
                finished_at = CASE WHEN $8 THEN $9 ELSE NULL END
          WHERE id = $1",
    )
    .bind(export.id.to_string())
    .bind(export.status.as_str())
    .bind(&export.folder)
    .bind(count(export.assets))
    .bind(count(export.files))
    .bind(count(export.bytes))
    .bind(&export.message)
    .bind(done)
    .bind(now())
    .execute(pool)
    .await
    .map_err(db_err)?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("export not found".into()));
    }
    Ok(())
}

pub async fn count_assets(pool: &Pool, library: LibraryId, include_trashed: bool) -> AppResult<u64> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assets WHERE library_id = $1 AND ($2 OR trashed_at IS NULL)")
        .bind(library.to_string())
        .bind(include_trashed)
        .fetch_one(pool)
        .await
        .map_err(db_err)?;
    ucount("count", n)
}

pub async fn assets(
    pool: &Pool,
    library: LibraryId,
    include_trashed: bool,
    after: Option<AssetId>,
    limit: u32,
) -> AppResult<Vec<ExportAssetRow>> {
    let rows = sqlx::query(concat!(
        "SELECT a.*,
                (SELECT ",
        json_array_agg!("path"),
        " FROM
                   (SELECT t.path AS path FROM asset_tags x JOIN tags t ON t.id = x.tag_id
                     WHERE x.asset_id = a.id ORDER BY t.path)) AS tags_json,
                (SELECT ",
        json_array_agg!("album_id"),
        " FROM
                   (SELECT i.album_id AS album_id FROM album_items i WHERE i.asset_id = a.id ORDER BY i.album_id))
                   AS albums_json,
                (SELECT ",
        json_array_agg!(concat!(
            json_object!(),
            "('root_id', root_id, 'relative_path', relative_path,
                                                     'size_bytes', size_bytes, 'sha256', sha256,
                                                     'presence', presence)"
        )),
        " FROM
                   (SELECT l.storage_root_id AS root_id, l.relative_path AS relative_path,
                           l.size_bytes AS size_bytes, l.content_sha256 AS sha256, l.presence AS presence
                      FROM asset_locations l WHERE l.asset_id = a.id ORDER BY l.storage_root_id, l.relative_path))
                   AS locations_json
           FROM assets a
          WHERE a.library_id = $1 AND ($2 OR a.trashed_at IS NULL) AND ($3 IS NULL OR a.id > $3)
          ORDER BY a.id LIMIT $4",
    ))
    .bind(library.to_string())
    .bind(include_trashed)
    .bind(after.map(|a| a.to_string()))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(asset_from_row).collect()
}

fn json<T: serde::de::DeserializeOwned>(row: &DbRow, column: &str) -> AppResult<T> {
    let text: String = get(row, column)?;
    serde_json::from_str(&text).map_err(|_| corrupt(column, text))
}

fn asset_from_row(row: &DbRow) -> AppResult<ExportAssetRow> {
    let albums: Vec<String> = json(row, "albums_json")?;
    Ok(ExportAssetRow {
        id: get_id(row, "id")?,
        kind: get_enum(row, "kind", MediaKind::parse)?,
        format: get_enum(row, "format", MediaFormat::parse)?,
        capture_local: get(row, "capture_local")?,
        capture_offset: get(row, "capture_offset")?,
        capture_source: get_enum(row, "capture_source", CaptureTimeSource::parse)?,
        width: get_u32(row, "width")?,
        height: get_u32(row, "height")?,
        orientation: get_u32(row, "orientation")?.map(|o| o as u16),
        duration_ms: get_u64(row, "duration_ms")?,
        camera_make: get(row, "camera_make")?,
        camera_model: get(row, "camera_model")?,
        lens_model: get(row, "lens_model")?,
        gps_latitude: get(row, "gps_latitude")?,
        gps_longitude: get(row, "gps_longitude")?,
        video_codec: get(row, "video_codec")?,
        audio_codec: get(row, "audio_codec")?,
        rating: get_u32(row, "rating")?.unwrap_or(0).min(5) as u8,
        favorite: get::<bool>(row, "favorite")?,
        flag: get_enum(row, "flag", Flag::parse)?,
        trashed_at: get::<Option<String>>(row, "trashed_at")?
            .map(|t| parse_ts("trashed_at", &t))
            .transpose()?,
        revision: get_u64(row, "revision")?.unwrap_or(0),
        tags: json(row, "tags_json")?,
        albums: albums
            .iter()
            .map(|a| a.parse::<AlbumId>().map_err(|_| corrupt("album_items.album_id", a)))
            .collect::<AppResult<_>>()?,
        locations: json(row, "locations_json")?,
    })
}

/// Organisation of every asset of a library, read in four queries (applying
/// an export; ADR 0022).
pub async fn organisation_snapshot(pool: &Pool, library: LibraryId) -> AppResult<OrganisationSnapshot> {
    let lib = library.to_string();
    let mut snapshot = OrganisationSnapshot::default();
    let rows = sqlx::query("SELECT id, revision, rating, favorite, flag FROM assets WHERE library_id = $1")
        .bind(&lib)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    for row in &rows {
        snapshot.assets.insert(
            get_id(row, "id")?,
            AssetMarks {
                revision: get_u64(row, "revision")?.unwrap_or(0),
                rating: get_u32(row, "rating")?.unwrap_or(0).min(5) as u8,
                favorite: get::<bool>(row, "favorite")?,
                flag: get_enum(row, "flag", Flag::parse)?,
            },
        );
    }
    let rows = sqlx::query(
        "SELECT at.asset_id, t.path FROM asset_tags at JOIN tags t ON t.id = at.tag_id WHERE t.library_id = $1",
    )
    .bind(&lib)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    for row in &rows {
        let id: AssetId = get_id(row, "asset_id")?;
        snapshot.tags.entry(id).or_default().push(get(row, "path")?);
    }
    let rows = sqlx::query(
        "SELECT DISTINCT l.content_sha256, l.asset_id FROM asset_locations l JOIN assets a ON a.id = l.asset_id
          WHERE a.library_id = $1",
    )
    .bind(&lib)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    for row in &rows {
        let id: AssetId = get_id(row, "asset_id")?;
        snapshot
            .content
            .entry(get(row, "content_sha256")?)
            .or_default()
            .push(id);
    }
    let rows = sqlx::query(
        "SELECT i.album_id, i.asset_id FROM album_items i JOIN albums b ON b.id = i.album_id WHERE b.library_id = $1",
    )
    .bind(&lib)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    for row in &rows {
        let album: AlbumId = get_id(row, "album_id")?;
        let asset: AssetId = get_id(row, "asset_id")?;
        snapshot.album_items.insert((album, asset));
    }
    Ok(snapshot)
}
