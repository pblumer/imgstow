//! [`CatalogRepository`] for SQLite.

use crate::SqliteCatalog;
use crate::convert::*;
use async_trait::async_trait;
use imgstow_application::model::*;
use imgstow_application::ports::CatalogRepository;
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{
    AccessMode, AssetId, Availability, CaptureTime, CaptureTimeSource, JobId, JobStatus, LibraryId, LocationId,
    MediaFormat, MediaKind, Presence, RelativeMediaPath, StorageRootId,
};
use sqlx::sqlite::SqliteRow;
use time::OffsetDateTime;

/// Columns of an asset row plus its primary file path and availability.
macro_rules! asset_select {
    () => {
        "SELECT a.*,
            (SELECT l.relative_path FROM asset_locations l
              WHERE l.asset_id = a.id
              ORDER BY (l.presence = 'present') DESC, l.id LIMIT 1) AS primary_path,
            EXISTS (SELECT 1 FROM asset_locations l JOIN storage_roots r ON r.id = l.storage_root_id
              WHERE l.asset_id = a.id AND l.presence = 'present' AND r.availability <> 'offline') AS available
         FROM assets a "
    };
}

/// Folder filter on `assets a` with parameters ?4 root, ?5 folder path,
/// ?6 recursive flag, ?7 LIKE pattern for subfolders. A NULL root disables it.
/// Only files that are present count: a deleted or moved file is no longer in
/// that folder (it stays visible in the library timeline as unavailable).
macro_rules! folder_condition {
    () => {
        "(?4 IS NULL OR EXISTS (SELECT 1 FROM asset_locations f
            WHERE f.asset_id = a.id AND f.storage_root_id = ?4 AND f.presence = 'present'
              AND (f.parent_path = ?5
                   OR (?6 = 1 AND (?5 = '' OR f.parent_path LIKE ?7 ESCAPE '\\')))))"
    };
}

/// Escapes `%`, `_` and `\` for a LIKE pattern with `ESCAPE '\'`.
fn escape_like(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Reads a storage root from a row whose `storage_roots` columns are unprefixed.
fn root_from_row(row: &SqliteRow) -> AppResult<StorageRoot> {
    let last_scan_at: Option<String> = get(row, "last_scan_at")?;
    Ok(StorageRoot {
        id: get_id(row, "id")?,
        library_id: get_id(row, "library_id")?,
        provider: get_enum(row, "provider", ProviderKind::parse)?,
        location: get(row, "location")?,
        display_name: get(row, "display_name")?,
        access_mode: get_enum(row, "access_mode", AccessMode::parse)?,
        availability: get_enum(row, "availability", Availability::parse)?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        last_scan_at: last_scan_at.map(|v| parse_ts("last_scan_at", &v)).transpose()?,
    })
}

fn job_from_row(row: &SqliteRow) -> AppResult<Job> {
    let finished_at: Option<String> = get(row, "finished_at")?;
    let c = |column: &str| -> AppResult<u64> { ucount(column, get(row, column)?) };
    Ok(Job {
        id: get_id(row, "id")?,
        kind: get_enum(row, "kind", JobKind::parse)?,
        library_id: get_id(row, "library_id")?,
        storage_root_id: get_opt_id(row, "storage_root_id")?,
        status: get_enum(row, "status", JobStatus::parse)?,
        discovered: c("discovered")?,
        processed: c("processed")?,
        added: c("added")?,
        updated: c("updated")?,
        unchanged: c("unchanged")?,
        missing: c("missing")?,
        error_count: c("error_count")?,
        warning_count: c("warning_count")?,
        message: get(row, "message")?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        finished_at: finished_at.map(|v| parse_ts("finished_at", &v)).transpose()?,
    })
}

/// Display dimensions: orientations 5..=8 rotate by 90° and swap the axes.
fn display_dimensions(width: Option<u32>, height: Option<u32>, orientation: Option<u16>) -> (Option<u32>, Option<u32>) {
    match orientation {
        Some(5..=8) => (height, width),
        _ => (width, height),
    }
}

fn summary_from_row(row: &SqliteRow) -> AppResult<AssetSummary> {
    let orientation = get_u32(row, "orientation")?.map(|o| o as u16);
    let (width, height) = display_dimensions(get_u32(row, "width")?, get_u32(row, "height")?, orientation);
    let primary_path: Option<String> = get(row, "primary_path")?;
    let file_name = primary_path
        .as_deref()
        .map(|p| p.rsplit('/').next().unwrap_or(p).to_owned())
        .unwrap_or_default();
    Ok(AssetSummary {
        id: get_id(row, "id")?,
        kind: get_enum(row, "kind", MediaKind::parse)?,
        format: get_enum(row, "format", MediaFormat::parse)?,
        file_name,
        capture_local: get(row, "capture_local")?,
        capture_offset: get(row, "capture_offset")?,
        capture_source: get_enum(row, "capture_source", CaptureTimeSource::parse)?,
        width,
        height,
        duration_ms: get_u64(row, "duration_ms")?,
        available: get::<bool>(row, "available")?,
    })
}

fn derivative_status_str(status: DerivativeStatus) -> &'static str {
    match status {
        DerivativeStatus::Ready => "ready",
        DerivativeStatus::Failed => "failed",
    }
}

fn parse_derivative_status(value: &str) -> Option<DerivativeStatus> {
    match value {
        "ready" => Some(DerivativeStatus::Ready),
        "failed" => Some(DerivativeStatus::Failed),
        _ => None,
    }
}

/// Opaque keyset cursor: `<capture_sort>|<asset id>`.
fn encode_cursor(sort: &str, id: &str) -> String {
    format!("{sort}|{id}")
}

fn decode_cursor(cursor: &str) -> AppResult<(String, String)> {
    let invalid = || AppError::InvalidInput("invalid page cursor".into());
    let (sort, id) = cursor.split_once('|').ok_or_else(invalid)?;
    CaptureTime::parse_local(sort).ok_or_else(invalid)?;
    let id: AssetId = id.parse().map_err(|_| invalid())?;
    Ok((sort.to_owned(), id.to_string()))
}

fn gps(metadata: &ExtractedMetadata) -> (Option<f64>, Option<f64>) {
    match metadata.gps {
        Some((lat, lon)) if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => (Some(lat), Some(lon)),
        _ => (None, None),
    }
}

#[async_trait]
impl CatalogRepository for SqliteCatalog {
    async fn create_library(&self, library: &Library) -> AppResult<()> {
        sqlx::query("INSERT INTO libraries (id, name, created_at) VALUES (?1, ?2, ?3)")
            .bind(library.id.to_string())
            .bind(&library.name)
            .bind(ts(library.created_at))
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_libraries(&self) -> AppResult<Vec<Library>> {
        let rows = sqlx::query("SELECT id, name, created_at FROM libraries ORDER BY created_at, id")
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(Library {
                    id: get_id(row, "id")?,
                    name: get(row, "name")?,
                    created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
                })
            })
            .collect()
    }

    async fn get_library(&self, id: LibraryId) -> AppResult<Option<Library>> {
        let row = sqlx::query("SELECT id, name, created_at FROM libraries WHERE id = ?1")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.map(|row| {
            Ok(Library {
                id: get_id(&row, "id")?,
                name: get(&row, "name")?,
                created_at: parse_ts("created_at", &get::<String>(&row, "created_at")?)?,
            })
        })
        .transpose()
    }

    async fn insert_storage_root(&self, root: &StorageRoot) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO storage_roots
               (id, library_id, provider, location, display_name, access_mode, availability, created_at, last_scan_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(root.id.to_string())
        .bind(root.library_id.to_string())
        .bind(root.provider.as_str())
        .bind(&root.location)
        .bind(&root.display_name)
        .bind(root.access_mode.as_str())
        .bind(root.availability.as_str())
        .bind(ts(root.created_at))
        .bind(root.last_scan_at.map(ts))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_storage_roots(&self, library: LibraryId) -> AppResult<Vec<StorageRoot>> {
        let rows = sqlx::query("SELECT * FROM storage_roots WHERE library_id = ?1 ORDER BY created_at, id")
            .bind(library.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.iter().map(root_from_row).collect()
    }

    async fn get_storage_root(&self, id: StorageRootId) -> AppResult<Option<StorageRoot>> {
        let row = sqlx::query("SELECT * FROM storage_roots WHERE id = ?1")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.as_ref().map(root_from_row).transpose()
    }

    async fn set_root_availability(&self, id: StorageRootId, availability: Availability) -> AppResult<()> {
        sqlx::query("UPDATE storage_roots SET availability = ?2 WHERE id = ?1")
            .bind(id.to_string())
            .bind(availability.as_str())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn set_root_scanned(&self, id: StorageRootId, at: OffsetDateTime) -> AppResult<()> {
        sqlx::query("UPDATE storage_roots SET last_scan_at = ?2 WHERE id = ?1")
            .bind(id.to_string())
            .bind(ts(at))
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn find_location(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<KnownLocation>> {
        let row = sqlx::query(
            "SELECT id, asset_id, size_bytes, modified_at_ns, content_sha256, presence, metadata_version
               FROM asset_locations WHERE storage_root_id = ?1 AND relative_path = ?2",
        )
        .bind(root.to_string())
        .bind(path.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(|row| {
            Ok(KnownLocation {
                id: get_id(&row, "id")?,
                asset_id: get_id(&row, "asset_id")?,
                size_bytes: ucount("size_bytes", get(&row, "size_bytes")?)?,
                modified_at: mtime_from_ns(get(&row, "modified_at_ns")?)?,
                content_sha256: get(&row, "content_sha256")?,
                presence: get_enum(&row, "presence", Presence::parse)?,
                metadata_version: u32::try_from(get::<i64>(&row, "metadata_version")?)
                    .map_err(|_| AppError::internal("invalid metadata_version in catalog"))?,
            })
        })
        .transpose()
    }

    async fn find_colliding_path(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<String>> {
        sqlx::query_scalar(
            "SELECT relative_path FROM asset_locations
              WHERE storage_root_id = ?1 AND collision_key = ?2 AND relative_path <> ?3
              ORDER BY relative_path LIMIT 1",
        )
        .bind(root.to_string())
        .bind(path.collision_key())
        .bind(path.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)
    }

    async fn insert_asset_with_location(&self, asset: &NewAsset, location: &NewLocation, job: JobId) -> AppResult<()> {
        if location.asset_id != asset.id {
            return Err(AppError::InvalidInput("location belongs to a different asset".into()));
        }
        let now = now();
        let m = &asset.metadata;
        let (lat, lon) = gps(m);
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO assets
               (id, library_id, kind, format, capture_local, capture_offset, capture_source, capture_sort,
                width, height, orientation, duration_ms, camera_make, camera_model, lens_model,
                gps_latitude, gps_longitude, video_codec, audio_codec, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?20)",
        )
        .bind(asset.id.to_string())
        .bind(asset.library_id.to_string())
        .bind(asset.kind.as_str())
        .bind(asset.format.as_str())
        .bind(asset.capture_time.local_string())
        .bind(asset.capture_time.offset_string())
        .bind(asset.capture_time.source.as_str())
        .bind(asset.capture_time.sort_key())
        .bind(m.width.filter(|w| *w > 0).map(i64::from))
        .bind(m.height.filter(|h| *h > 0).map(i64::from))
        .bind(m.orientation.filter(|o| (1..=8).contains(o)).map(i64::from))
        .bind(m.duration_ms.map(count))
        .bind(&m.camera_make)
        .bind(&m.camera_model)
        .bind(&m.lens_model)
        .bind(lat)
        .bind(lon)
        .bind(&m.video_codec)
        .bind(&m.audio_codec)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO asset_locations
               (id, asset_id, storage_root_id, relative_path, collision_key, size_bytes, modified_at_ns,
                content_sha256, presence, last_seen_job, created_at, updated_at, parent_path, metadata_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'present', ?9, ?10, ?10, ?11, ?12)",
        )
        .bind(location.id.to_string())
        .bind(location.asset_id.to_string())
        .bind(location.storage_root_id.to_string())
        .bind(location.relative_path.as_str())
        .bind(location.relative_path.collision_key())
        .bind(count(location.size_bytes))
        .bind(mtime_ns(location.modified_at))
        .bind(&location.content_sha256)
        .bind(job.to_string())
        .bind(&now)
        .bind(location.relative_path.parent())
        .bind(i64::from(location.metadata_version))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn update_location_content(
        &self,
        location: LocationId,
        asset: AssetId,
        format: MediaFormat,
        metadata: &ExtractedMetadata,
        capture: &CaptureTime,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
        sha256: &str,
        job: JobId,
        metadata_version: u32,
    ) -> AppResult<()> {
        let now = now();
        let m = metadata;
        let (lat, lon) = gps(m);
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let changed = sqlx::query(
            "UPDATE asset_locations
                SET size_bytes = ?3, modified_at_ns = ?4, content_sha256 = ?5, presence = 'present',
                    last_seen_job = ?6, updated_at = ?7, metadata_version = ?8
              WHERE id = ?1 AND asset_id = ?2",
        )
        .bind(location.to_string())
        .bind(asset.to_string())
        .bind(count(size_bytes))
        .bind(mtime_ns(modified_at))
        .bind(sha256)
        .bind(job.to_string())
        .bind(&now)
        .bind(i64::from(metadata_version))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?
        .rows_affected();
        if changed != 1 {
            return Err(AppError::NotFound(format!("location {location} of asset {asset}")));
        }
        sqlx::query(
            "UPDATE assets
                SET kind = ?2, format = ?3, capture_local = ?4, capture_offset = ?5, capture_source = ?6,
                    capture_sort = ?7, width = ?8, height = ?9, orientation = ?10, duration_ms = ?11,
                    camera_make = ?12, camera_model = ?13, lens_model = ?14, gps_latitude = ?15,
                    gps_longitude = ?16, video_codec = ?17, audio_codec = ?18,
                    revision = revision + 1, updated_at = ?19
              WHERE id = ?1",
        )
        .bind(asset.to_string())
        .bind(format.kind().as_str())
        .bind(format.as_str())
        .bind(capture.local_string())
        .bind(capture.offset_string())
        .bind(capture.source.as_str())
        .bind(capture.sort_key())
        .bind(m.width.filter(|w| *w > 0).map(i64::from))
        .bind(m.height.filter(|h| *h > 0).map(i64::from))
        .bind(m.orientation.filter(|o| (1..=8).contains(o)).map(i64::from))
        .bind(m.duration_ms.map(count))
        .bind(&m.camera_make)
        .bind(&m.camera_model)
        .bind(&m.lens_model)
        .bind(lat)
        .bind(lon)
        .bind(&m.video_codec)
        .bind(&m.audio_codec)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn mark_location_seen(
        &self,
        location: LocationId,
        job: JobId,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE asset_locations
                SET presence = 'present', last_seen_job = ?2, size_bytes = ?3, modified_at_ns = ?4,
                    updated_at = CASE WHEN presence = 'present' AND size_bytes = ?3
                                       AND modified_at_ns IS ?4 THEN updated_at ELSE ?5 END
              WHERE id = ?1",
        )
        .bind(location.to_string())
        .bind(job.to_string())
        .bind(count(size_bytes))
        .bind(mtime_ns(modified_at))
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn mark_unseen_missing(&self, root: StorageRootId, job: JobId) -> AppResult<u64> {
        let result = sqlx::query(
            "UPDATE asset_locations SET presence = 'missing', updated_at = ?3
              WHERE storage_root_id = ?1 AND presence = 'present' AND last_seen_job IS NOT ?2",
        )
        .bind(root.to_string())
        .bind(job.to_string())
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected())
    }

    async fn list_assets(
        &self,
        library: LibraryId,
        folder: Option<&FolderFilter>,
        cursor: Option<&str>,
        limit: u32,
    ) -> AppResult<AssetPage> {
        let limit = limit.clamp(1, 1000);
        let fetch = i64::from(limit) + 1;
        let (sort, id) = match cursor {
            Some(cursor) => {
                let (sort, id) = decode_cursor(cursor)?;
                (Some(sort), Some(id))
            }
            None => (None, None),
        };
        // Parameters ?4..?7 select the folder; all NULL means the whole library.
        let root = folder.map(|f| f.root.to_string());
        let path = folder.map(|f| f.path.clone());
        let recursive = folder.map(|f| f.recursive);
        let below = folder.map(|f| format!("{}/%", escape_like(&f.path)));
        // ?2/?3 cursor, ?4..?7 folder (all NULL: whole library), ?8 limit.
        let query = match sort {
            None => sqlx::query(concat!(
                asset_select!(),
                "WHERE a.library_id = ?1 AND ?2 IS NULL AND ?3 IS NULL AND ",
                folder_condition!(),
                " ORDER BY a.capture_sort DESC, a.id DESC LIMIT ?8"
            )),
            Some(_) => sqlx::query(concat!(
                asset_select!(),
                "WHERE a.library_id = ?1
                   AND (a.capture_sort < ?2 OR (a.capture_sort = ?2 AND a.id < ?3)) AND ",
                folder_condition!(),
                " ORDER BY a.capture_sort DESC, a.id DESC LIMIT ?8"
            )),
        };
        let rows = query
            .bind(library.to_string())
            .bind(&sort)
            .bind(&id)
            .bind(&root)
            .bind(&path)
            .bind(recursive)
            .bind(&below)
            .bind(fetch)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        let has_more = rows.len() > limit as usize;
        let page = &rows[..rows.len().min(limit as usize)];
        let next_cursor = match (has_more, page.last()) {
            (true, Some(last)) => Some(encode_cursor(
                &get::<String>(last, "capture_sort")?,
                &get::<String>(last, "id")?,
            )),
            _ => None,
        };
        let items = page.iter().map(summary_from_row).collect::<AppResult<Vec<_>>>()?;
        let total: i64 = sqlx::query_scalar(concat!(
            "SELECT COUNT(*) FROM assets a WHERE a.library_id = ?1 AND ?2 IS NULL AND ?3 IS NULL AND ",
            folder_condition!()
        ))
        .bind(library.to_string())
        .bind(None::<String>)
        .bind(None::<String>)
        .bind(&root)
        .bind(&path)
        .bind(recursive)
        .bind(&below)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(AssetPage {
            items,
            next_cursor,
            total: ucount("count", total)?,
        })
    }

    async fn folder_counts(&self, root: StorageRootId) -> AppResult<Vec<FolderCount>> {
        let rows = sqlx::query(
            "SELECT parent_path, COUNT(*) AS n FROM asset_locations
              WHERE storage_root_id = ?1 AND presence = 'present' GROUP BY parent_path",
        )
        .bind(root.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(FolderCount {
                    path: get(row, "parent_path")?,
                    count: ucount("n", get(row, "n")?)?,
                })
            })
            .collect()
    }

    async fn get_asset(&self, id: AssetId) -> AppResult<Option<AssetDetail>> {
        let Some(row) = sqlx::query(concat!(asset_select!(), "WHERE a.id = ?1"))
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?
        else {
            return Ok(None);
        };
        let summary = summary_from_row(&row)?;
        let location_rows = sqlx::query(
            "SELECT l.id, l.storage_root_id, r.display_name, l.relative_path, l.size_bytes, l.content_sha256,
                    l.presence, r.availability, r.access_mode
               FROM asset_locations l JOIN storage_roots r ON r.id = l.storage_root_id
              WHERE l.asset_id = ?1
              ORDER BY (l.presence = 'present') DESC, l.id",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        let locations = location_rows
            .iter()
            .map(|l| {
                Ok(AssetLocationView {
                    id: get_id(l, "id")?,
                    storage_root_id: get_id(l, "storage_root_id")?,
                    root_display_name: get(l, "display_name")?,
                    relative_path: get(l, "relative_path")?,
                    size_bytes: ucount("size_bytes", get(l, "size_bytes")?)?,
                    content_sha256: get(l, "content_sha256")?,
                    presence: get_enum(l, "presence", Presence::parse)?,
                    root_availability: get_enum(l, "availability", Availability::parse)?,
                    access_mode: get_enum(l, "access_mode", AccessMode::parse)?,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        Ok(Some(AssetDetail {
            summary,
            library_id: get_id(&row, "library_id")?,
            orientation: get_u32(&row, "orientation")?.map(|o| o as u16),
            camera_make: get(&row, "camera_make")?,
            camera_model: get(&row, "camera_model")?,
            lens_model: get(&row, "lens_model")?,
            gps_latitude: get(&row, "gps_latitude")?,
            gps_longitude: get(&row, "gps_longitude")?,
            video_codec: get(&row, "video_codec")?,
            audio_codec: get(&row, "audio_codec")?,
            locations,
        }))
    }

    async fn readable_location(
        &self,
        asset: AssetId,
    ) -> AppResult<Option<(StorageRoot, RelativeMediaPath, String, MediaFormat)>> {
        let row = sqlx::query(
            "SELECT r.*, l.relative_path AS loc_path, l.content_sha256 AS loc_sha256, a.format AS asset_format
               FROM asset_locations l
               JOIN storage_roots r ON r.id = l.storage_root_id
               JOIN assets a ON a.id = l.asset_id
              WHERE l.asset_id = ?1 AND l.presence = 'present' AND r.availability <> 'offline'
              ORDER BY (r.availability = 'online') DESC, l.id LIMIT 1",
        )
        .bind(asset.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(|row| {
            let root = root_from_row(&row)?;
            let raw_path: String = get(&row, "loc_path")?;
            let path = RelativeMediaPath::new(raw_path.clone()).map_err(|_| corrupt("relative_path", raw_path))?;
            let sha256: String = get(&row, "loc_sha256")?;
            let format = get_enum(&row, "asset_format", MediaFormat::parse)?;
            Ok((root, path, sha256, format))
        })
        .transpose()
    }

    async fn create_job(&self, job: &Job) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO jobs
               (id, kind, library_id, storage_root_id, status, discovered, processed, added, updated, unchanged,
                missing, error_count, warning_count, message, created_at, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        )
        .bind(job.id.to_string())
        .bind(job.kind.as_str())
        .bind(job.library_id.to_string())
        .bind(job.storage_root_id.map(|r| r.to_string()))
        .bind(job.status.as_str())
        .bind(count(job.discovered))
        .bind(count(job.processed))
        .bind(count(job.added))
        .bind(count(job.updated))
        .bind(count(job.unchanged))
        .bind(count(job.missing))
        .bind(count(job.error_count))
        .bind(count(job.warning_count))
        .bind(&job.message)
        .bind(ts(job.created_at))
        .bind(job.finished_at.map(ts))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn update_job_progress(&self, id: JobId, progress: &JobProgress) -> AppResult<()> {
        // Issue counters are also incremented by `add_job_issue`; never lower them.
        sqlx::query(
            "UPDATE jobs
                SET status = CASE WHEN status = 'queued' THEN 'running' ELSE status END,
                    discovered = ?2, processed = ?3, added = ?4, updated = ?5, unchanged = ?6, missing = ?7,
                    error_count = MAX(error_count, ?8), warning_count = MAX(warning_count, ?9)
              WHERE id = ?1 AND status IN ('queued', 'running')",
        )
        .bind(id.to_string())
        .bind(count(progress.discovered))
        .bind(count(progress.processed))
        .bind(count(progress.added))
        .bind(count(progress.updated))
        .bind(count(progress.unchanged))
        .bind(count(progress.missing))
        .bind(count(progress.error_count))
        .bind(count(progress.warning_count))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn finish_job(
        &self,
        id: JobId,
        status: JobStatus,
        progress: &JobProgress,
        message: Option<&str>,
    ) -> AppResult<()> {
        if !status.is_terminal() {
            return Err(AppError::InvalidInput(format!(
                "'{}' is not a final job status",
                status.as_str()
            )));
        }
        let changed = sqlx::query(
            "UPDATE jobs
                SET status = ?2, discovered = ?3, processed = ?4, added = ?5, updated = ?6, unchanged = ?7,
                    missing = ?8, error_count = MAX(error_count, ?9), warning_count = MAX(warning_count, ?10),
                    message = ?11, finished_at = ?12
              WHERE id = ?1 AND status IN ('queued', 'running')",
        )
        .bind(id.to_string())
        .bind(status.as_str())
        .bind(count(progress.discovered))
        .bind(count(progress.processed))
        .bind(count(progress.added))
        .bind(count(progress.updated))
        .bind(count(progress.unchanged))
        .bind(count(progress.missing))
        .bind(count(progress.error_count))
        .bind(count(progress.warning_count))
        .bind(message)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?
        .rows_affected();
        if changed == 0 {
            return Err(AppError::Conflict(format!("job {id} is not active")));
        }
        Ok(())
    }

    async fn add_job_issue(&self, id: JobId, severity: IssueSeverity, item: &str, message: &str) -> AppResult<()> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        sqlx::query("INSERT INTO job_issues (job_id, severity, item, message, created_at) VALUES (?1, ?2, ?3, ?4, ?5)")
            .bind(id.to_string())
            .bind(severity.as_str())
            .bind(item)
            .bind(message)
            .bind(now())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let query = match severity {
            IssueSeverity::Warning => "UPDATE jobs SET warning_count = warning_count + 1 WHERE id = ?1",
            IssueSeverity::Error => "UPDATE jobs SET error_count = error_count + 1 WHERE id = ?1",
        };
        sqlx::query(query)
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn get_job(&self, id: JobId) -> AppResult<Option<Job>> {
        let row = sqlx::query("SELECT * FROM jobs WHERE id = ?1")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.as_ref().map(job_from_row).transpose()
    }

    async fn list_job_issues(&self, id: JobId, limit: u32) -> AppResult<Vec<JobItemIssue>> {
        let rows = sqlx::query("SELECT severity, item, message FROM job_issues WHERE job_id = ?1 ORDER BY id LIMIT ?2")
            .bind(id.to_string())
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(JobItemIssue {
                    severity: get_enum(row, "severity", IssueSeverity::parse)?,
                    item: get(row, "item")?,
                    message: get(row, "message")?,
                })
            })
            .collect()
    }

    async fn list_jobs(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Job>> {
        let rows = sqlx::query("SELECT * FROM jobs WHERE library_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2")
            .bind(library.to_string())
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.iter().map(job_from_row).collect()
    }

    async fn active_job_for_root(&self, root: StorageRootId) -> AppResult<Option<JobId>> {
        let id: Option<String> = sqlx::query_scalar(
            "SELECT id FROM jobs WHERE storage_root_id = ?1 AND status IN ('queued', 'running')
              ORDER BY created_at LIMIT 1",
        )
        .bind(root.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        id.map(|id| id.parse().map_err(|_| corrupt("jobs.id", id))).transpose()
    }

    async fn mark_stale_jobs_interrupted(&self) -> AppResult<u64> {
        let result = sqlx::query(
            "UPDATE jobs SET status = 'interrupted', finished_at = ?1,
                    message = COALESCE(message, 'the application stopped while this job was running')
              WHERE status IN ('queued', 'running')",
        )
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected())
    }

    async fn get_derivative(
        &self,
        library: LibraryId,
        sha256: &str,
        variant: &str,
    ) -> AppResult<Option<DerivativeRecord>> {
        let row = sqlx::query(
            "SELECT status, generator, error FROM derivatives WHERE library_id = ?1 AND sha256 = ?2 AND variant = ?3",
        )
        .bind(library.to_string())
        .bind(sha256)
        .bind(variant)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(|row| {
            Ok(DerivativeRecord {
                status: get_enum(&row, "status", parse_derivative_status)?,
                generator: get(&row, "generator")?,
                error: get(&row, "error")?,
            })
        })
        .transpose()
    }

    async fn put_derivative(
        &self,
        library: LibraryId,
        sha256: &str,
        variant: &str,
        record: &DerivativeRecord,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO derivatives (library_id, sha256, variant, status, generator, error, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (library_id, sha256, variant) DO UPDATE
               SET status = excluded.status, generator = excluded.generator, error = excluded.error,
                   updated_at = excluded.updated_at",
        )
        .bind(library.to_string())
        .bind(sha256)
        .bind(variant)
        .bind(derivative_status_str(record.status))
        .bind(&record.generator)
        .bind(&record.error)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn append_audit(&self, action: &str, subject: &str, details: serde_json::Value) -> AppResult<()> {
        sqlx::query("INSERT INTO audit_events (at, action, subject, details) VALUES (?1, ?2, ?3, ?4)")
            .bind(now())
            .bind(action)
            .bind(subject)
            .bind(details.to_string())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_dimensions_swap_for_rotated_orientations() {
        assert_eq!(
            display_dimensions(Some(4000), Some(3000), Some(1)),
            (Some(4000), Some(3000))
        );
        assert_eq!(
            display_dimensions(Some(4000), Some(3000), Some(6)),
            (Some(3000), Some(4000))
        );
        assert_eq!(
            display_dimensions(Some(4000), Some(3000), None),
            (Some(4000), Some(3000))
        );
    }

    #[test]
    fn cursor_roundtrip_and_rejection() {
        let id = AssetId::new().to_string();
        let c = encode_cursor("2023-07-14T16:30:05", &id);
        assert_eq!(decode_cursor(&c).unwrap(), ("2023-07-14T16:30:05".to_owned(), id));
        assert!(decode_cursor("garbage").is_err());
        assert!(decode_cursor("2023-07-14T16:30:05|not-a-uuid").is_err());
        assert!(decode_cursor("x' OR 1=1 --|00000000-0000-0000-0000-000000000000").is_err());
    }
}
