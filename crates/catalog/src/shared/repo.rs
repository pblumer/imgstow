//! [`CatalogRepository`]: the queries shared by SQLite and PostgreSQL (ADR 0063).

use super::Catalog;
use super::convert::*;
use super::{Conn, DIALECT, Db, DbRow};
use crate::Dialect;
use async_trait::async_trait;
use imgstow_application::model::*;
use imgstow_application::ports::CatalogRepository;
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{
    AccessMode, AlbumId, AlbumName, AssetId, Availability, CaptureTime, CaptureTimeSource, ExportId, Flag, ImportId,
    JobId, JobStatus, LibraryId, LocationId, MAX_RATING, MediaFormat, MediaKind, Presence, RelativeMediaPath,
    SearchTerms, SmartAlbumId, StorageRootId, TagId, TagPath, TransferId,
};
use sqlx::QueryBuilder;
use time::OffsetDateTime;

/// True when a present copy is on a storage root that is not offline.
macro_rules! online_copy {
    () => {
        "EXISTS (SELECT 1 FROM asset_locations l JOIN storage_roots r ON r.id = l.storage_root_id
              WHERE l.asset_id = a.id AND l.presence = 'present' AND r.availability <> 'offline')"
    };
}

/// True when the original is in the offline store (ADR 0050).
macro_rules! offline_copy {
    () => {
        "EXISTS (SELECT 1 FROM asset_locations c JOIN offline_copies o ON o.sha256 = c.content_sha256
              WHERE c.asset_id = a.id)"
    };
}

/// Ids of assets with at least one copy that cannot be read now (missing, or on
/// an offline root). Usually a small set, found through indexes: only these
/// assets need the per-asset check for an online copy.
macro_rules! unavailable_copies {
    () => {
        "SELECT u.asset_id FROM asset_locations u WHERE u.presence = 'missing'
         UNION ALL
         SELECT u.asset_id FROM storage_roots r JOIN asset_locations u ON u.storage_root_id = r.id
          WHERE r.availability = 'offline'"
    };
}

/// Columns of an asset row plus its primary file path and availability.
macro_rules! asset_select {
    () => {
        concat!(
            "SELECT a.*,
            (SELECT l.relative_path FROM asset_locations l
              WHERE l.asset_id = a.id
              ORDER BY (l.presence = 'present') DESC, l.id LIMIT 1) AS primary_path,
            (SELECT CASE WHEN v.edited = TRUE THEN v.id || '-' || v.revision END FROM edit_variants v
              WHERE v.asset_id = a.id
              ORDER BY v.updated_at DESC, v.id DESC LIMIT 1) AS edit_key,
            (SELECT p.id FROM assets p WHERE p.paired_photo_id = a.id LIMIT 1) AS live_video_id,
            ",
            "(",
            online_copy!(),
            " OR ",
            offline_copy!(),
            ") AS available
         FROM assets a "
        )
    };
}

/// Appends the timeline conditions (after `WHERE a.library_id = ?`): kind,
/// marks, tag, smart album rule, album and folder. Only files that are present count for a folder: a deleted or moved
/// file is no longer in that folder (it stays visible in the library timeline
/// as unavailable). Only fixed SQL text is pushed; values are bound.
fn push_filter(query: &mut QueryBuilder<Db>, filter: &TimelineFilter) {
    query.push(if filter.trash {
        " AND a.trashed_at IS NOT NULL"
    } else {
        " AND a.trashed_at IS NULL"
    });
    // The video of a Live Photo is shown through its photo (ADR 0045).
    query.push(" AND a.paired_photo_id IS NULL");
    push_kind(query, filter.kind);
    let marks_of = filter.marks_of.map(|u| u.to_string());
    push_marks(
        query,
        marks_of.as_deref(),
        filter.min_rating,
        filter.favorite,
        filter.flag,
    );
    if let Some(tag) = &filter.tag {
        push_tag(query, tag);
    }
    if let Some(rule) = &filter.rule {
        push_rule(query, marks_of.as_deref(), rule);
    }
    if let Some(search) = &filter.search {
        push_search(query, search);
    }
    if let Some(area) = filter.area {
        push_area(query, area);
    }
    match filter.storage {
        None => {}
        Some(StorageFilter::Local) => {
            query.push(
                " AND a.id IN (SELECT s.asset_id FROM asset_locations s JOIN storage_roots r ON r.id = s.storage_root_id
                    WHERE s.presence = 'present' AND r.provider = 'filesystem')",
            );
        }
        Some(StorageFilter::Remote) => {
            query.push(
                " AND a.id IN (SELECT s.asset_id FROM asset_locations s JOIN storage_roots r ON r.id = s.storage_root_id
                    WHERE s.presence = 'present' AND r.provider <> 'filesystem')",
            );
        }
        Some(StorageFilter::OfflineCopy) => {
            query.push(concat!(" AND ", offline_copy!()));
        }
        Some(StorageFilter::Unreachable) => {
            query.push(concat!(
                " AND a.id IN (",
                unavailable_copies!(),
                ") AND NOT ",
                online_copy!(),
                " AND NOT ",
                offline_copy!()
            ));
        }
    }
    if let Some(album) = filter.album {
        query.push(" AND a.id IN (SELECT i.asset_id FROM album_items i WHERE i.album_id = ");
        query.push_bind(album.to_string());
        query.push(")");
    }
    if let Some(folder) = &filter.folder {
        query.push(
            " AND a.id IN (SELECT f.asset_id FROM asset_locations f
                WHERE f.presence = 'present' AND f.storage_root_id = ",
        );
        query.push_bind(folder.root.to_string());
        match (folder.recursive, folder.path.as_str()) {
            (true, "") => {}
            (true, path) => {
                // Subfolders are `path/...`: the range from "path/" up to
                // "path0" ('0' follows '/') can use the folder index, unlike LIKE.
                query.push(" AND (f.parent_path = ");
                query.push_bind(path.to_owned());
                query.push(" OR (f.parent_path >= ");
                query.push_bind(format!("{path}/"));
                query.push(" AND f.parent_path < ");
                query.push_bind(format!("{path}0"));
                query.push("))");
            }
            (false, path) => {
                query.push(" AND f.parent_path = ");
                query.push_bind(path.to_owned());
            }
        }
        query.push(")");
    }
}

/// Text search over the search documents (migration 0011).
///
/// SQLite: terms of three or more characters through the trigram index,
/// shorter ones by substring (lower-cased, ASCII only) over the matching
/// documents. The set of matches is built once; `+a.id` keeps SQLite from
/// looping over it by primary key, so pages follow the timeline index and stop
/// early even when a term matches most of the library (ADR 0020 has the
/// measurements).
///
/// PostgreSQL (ADR 0063): every term as a substring of the lower-case text
/// without accents, which a trigram index covers.
fn push_search(query: &mut QueryBuilder<Db>, search: &SearchTerms) {
    if DIALECT == Dialect::Postgres {
        query.push(" AND a.id IN (SELECT d.asset_id FROM search_docs d WHERE TRUE");
        for term in search.terms() {
            query.push(" AND d.norm LIKE '%' || lower(unaccent(");
            query.push_bind(like_pattern(term));
            query.push(")) || '%'");
        }
        query.push(")");
        return;
    }
    query.push(" AND +a.id IN (SELECT d.asset_id FROM search_docs d WHERE 1 = 1");
    if let Some(fts) = search.fts_query() {
        query.push(" AND d.id IN (SELECT rowid FROM search_index WHERE search_index MATCH ");
        query.push_bind(fts);
        query.push(")");
    }
    for term in search.short_terms() {
        query.push(" AND instr(lower(d.text), lower(");
        query.push_bind(term.to_owned());
        query.push(")) > 0");
    }
    query.push(")");
}

/// `text` for LIKE, its wildcards and the escape character taken literally.
fn like_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn push_kind(query: &mut QueryBuilder<Db>, kind: Option<KindFilter>) {
    match kind {
        None => {}
        Some(KindFilter::Photos) => {
            query.push(" AND a.kind IN ('image', 'raw')");
        }
        Some(KindFilter::Videos) => {
            query.push(" AND a.kind = 'video'");
        }
    }
}

/// Media with a position inside the area; across the 180° meridian the
/// longitudes wrap.
fn push_area(query: &mut QueryBuilder<Db>, area: GeoArea) {
    let (south, west, north, east) = area.degrees();
    query.push(" AND a.gps_latitude BETWEEN ");
    query.push_bind(south);
    query.push(" AND ");
    query.push_bind(north);
    if west <= east {
        query.push(" AND a.gps_longitude BETWEEN ");
        query.push_bind(west);
        query.push(" AND ");
        query.push_bind(east);
    } else {
        query.push(" AND (a.gps_longitude >= ");
        query.push_bind(west);
        query.push(" OR a.gps_longitude <= ");
        query.push_bind(east);
        query.push(")");
    }
}

/// Stars, favourite and flag. With `marks_of`, the account's own stars and
/// favourite count where it has set them (ADR 0056).
fn push_marks(
    query: &mut QueryBuilder<Db>,
    marks_of: Option<&str>,
    min_rating: Option<u8>,
    favorite: bool,
    flag: Option<Flag>,
) {
    let mark = |query: &mut QueryBuilder<Db>, column: &'static str| match marks_of {
        None => {
            query.push(" AND a.");
            query.push(column);
        }
        Some(user) => {
            query.push(" AND COALESCE((SELECT m.");
            query.push(column);
            query.push(" FROM asset_marks m WHERE m.user_id = ");
            query.push_bind(user.to_owned());
            query.push(" AND m.asset_id = a.id), a.");
            query.push(column);
            query.push(")");
        }
    };
    if let Some(min) = min_rating {
        mark(query, "rating");
        query.push(" >= ");
        query.push_bind(i64::from(min));
    }
    if favorite {
        mark(query, "favorite");
        query.push(" = TRUE");
    }
    if let Some(flag) = flag {
        query.push(" AND a.flag = ");
        query.push_bind(flag.as_str());
    }
}

/// The tag or any tag below it (`key/...`), as an index range on the key.
fn push_tag(query: &mut QueryBuilder<Db>, tag: &TagPath) {
    let key = tag.key();
    query.push(
        " AND a.id IN (SELECT at.asset_id FROM asset_tags at JOIN tags t ON t.id = at.tag_id
            WHERE t.key = ",
    );
    query.push_bind(key.clone());
    query.push(" OR (t.key >= ");
    query.push_bind(format!("{key}/"));
    query.push(" AND t.key < ");
    query.push_bind(format!("{key}0"));
    query.push("))");
}

/// ` AND a.<column> IN (?, ?, ...)` for a non-empty list.
fn push_in(query: &mut QueryBuilder<Db>, column: &'static str, values: impl Iterator<Item = String>) {
    let mut values = values.peekable();
    if values.peek().is_none() {
        return;
    }
    query.push(" AND ");
    query.push(column);
    query.push(" IN (");
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value);
    }
    query.push(")");
}

/// Conditions of a smart album rule (validated by the service). Only fixed SQL
/// text is pushed; every value is bound.
fn push_rule(query: &mut QueryBuilder<Db>, marks_of: Option<&str>, rule: &SmartRule) {
    push_kind(query, rule.kind);
    push_marks(query, marks_of, rule.min_rating, rule.favorite, rule.flag);
    push_in(query, "a.format", rule.formats.iter().map(|f| f.as_str().to_owned()));
    push_in(query, "a.camera_model", rule.cameras.iter().cloned());
    push_in(query, "a.lens_model", rule.lenses.iter().cloned());
    // Whole local capture days: 'T' follows the date and '~' sorts after any time.
    if let Some(from) = &rule.captured_from {
        query.push(" AND a.capture_local >= ");
        query.push_bind(format!("{from}T"));
    }
    if let Some(to) = &rule.captured_to {
        query.push(" AND a.capture_local < ");
        query.push_bind(format!("{to}T~"));
    }
    match rule.location {
        None => {}
        Some(LocationRule::Known) => {
            query.push(" AND a.gps_latitude IS NOT NULL AND a.gps_longitude IS NOT NULL");
        }
        Some(LocationRule::Unknown) => {
            query.push(" AND (a.gps_latitude IS NULL OR a.gps_longitude IS NULL)");
        }
    }
    for tag in &rule.tags {
        match TagPath::new(tag) {
            Ok(tag) => push_tag(query, &tag),
            // Never widen a rule: an unreadable tag matches nothing.
            Err(_) => {
                query.push(" AND 0");
            }
        }
    }
    // An asset without unavailable copies is online; only the others need the
    // per-asset check (the set is built once per query).
    match rule.availability {
        None => {}
        Some(OnlineRule::Online) => {
            query.push(concat!(
                " AND (a.id NOT IN (",
                unavailable_copies!(),
                ") OR ",
                online_copy!(),
                " OR ",
                offline_copy!(),
                ")"
            ));
        }
        Some(OnlineRule::Offline) => {
            query.push(concat!(
                " AND a.id IN (",
                unavailable_copies!(),
                ") AND NOT ",
                online_copy!(),
                " AND NOT ",
                offline_copy!()
            ));
        }
    }
    match rule.edited {
        None => {}
        Some(true) => {
            query.push(" AND a.id IN (SELECT e.asset_id FROM edit_variants e WHERE e.edited = TRUE)");
        }
        Some(false) => {
            query.push(" AND a.id NOT IN (SELECT e.asset_id FROM edit_variants e WHERE e.edited = TRUE)");
        }
    }
    if !rule.storage_roots.is_empty() {
        query.push(" AND a.id IN (SELECT s.asset_id FROM asset_locations s WHERE s.presence = 'present'");
        push_in(
            query,
            "s.storage_root_id",
            rule.storage_roots.iter().map(ToString::to_string),
        );
        query.push(")");
    }
    if !rule.import_sources.is_empty() {
        // Media copied by an import from one of these folders. Imports create
        // assets in their own library, so the outer library condition suffices
        // (and keeps the subquery uncorrelated).
        query.push(
            " AND a.id IN (SELECT ii.asset_id FROM imports im JOIN import_items ii ON ii.import_id = im.id
               WHERE ii.state = 'committed' AND ii.asset_id IS NOT NULL",
        );
        push_in(query, "im.source", rule.import_sources.iter().cloned());
        query.push(")");
    }
}

fn order_sql(order: TimelineOrder) -> &'static str {
    match order {
        TimelineOrder::Newest => " ORDER BY a.capture_local DESC, a.id DESC",
        TimelineOrder::Oldest => " ORDER BY a.capture_local ASC, a.id ASC",
        TimelineOrder::Manual => " ORDER BY i.position, i.asset_id",
    }
}

/// Filter rules as stored: JSON, or NULL without rules.
fn filter_json(filter: &imgstow_domain::ScanFilter) -> AppResult<Option<String>> {
    if filter.is_empty() {
        return Ok(None);
    }
    serde_json::to_string(filter).map(Some).map_err(AppError::internal)
}

/// Reads a storage root from a row whose `storage_roots` columns are unprefixed.
fn root_from_row(row: &DbRow) -> AppResult<StorageRoot> {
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
        scan_filter: match get::<Option<String>>(row, "scan_filter")? {
            Some(json) => serde_json::from_str(&json).map_err(|_| corrupt("scan_filter", &json))?,
            None => imgstow_domain::ScanFilter::default(),
        },
        auto_scan_minutes: get::<Option<i64>>(row, "auto_scan_minutes")?
            .map(|m| u32::try_from(m).map_err(|_| corrupt("auto_scan_minutes", m)))
            .transpose()?,
        connection: match get::<Option<String>>(row, "connection")? {
            Some(json) => Some(serde_json::from_str(&json).map_err(|_| corrupt("connection", &json))?),
            None => None,
        },
    })
}

fn job_from_row(row: &DbRow) -> AppResult<Job> {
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

fn retention(row: &DbRow) -> AppResult<u32> {
    let days: i64 = get(row, "trash_retention_days")?;
    u32::try_from(days).map_err(|_| corrupt("trash_retention_days", days))
}

fn summary_from_row(row: &DbRow) -> AppResult<AssetSummary> {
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
        rating: get_u32(row, "rating")?.unwrap_or(0).min(u32::from(MAX_RATING)) as u8,
        favorite: get::<bool>(row, "favorite")?,
        flag: get_enum(row, "flag", Flag::parse)?,
        revision: get_u64(row, "revision")?.unwrap_or(0),
        edit: get(row, "edit_key")?,
        motion: if get::<Option<String>>(row, "live_video_id")?.is_some() {
            Some(MotionKind::Live)
        } else if get::<Option<i64>>(row, "motion_video_bytes")?.is_some() {
            Some(MotionKind::Embedded)
        } else {
            None
        },
        trashed_at: get::<Option<String>>(row, "trashed_at")?
            .map(|t| parse_ts("trashed_at", &t))
            .transpose()?,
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

/// Opaque keyset cursor: `<order>|<key>|<asset id>` (`n` newest, `o` oldest:
/// the key is the local capture time; `m` manual: the album position).
fn encode_cursor(order: TimelineOrder, key: &str, id: &str) -> String {
    let order = match order {
        TimelineOrder::Newest => 'n',
        TimelineOrder::Oldest => 'o',
        TimelineOrder::Manual => 'm',
    };
    format!("{order}|{key}|{id}")
}

fn decode_cursor(cursor: &str, expected: TimelineOrder) -> AppResult<(String, String)> {
    let invalid = || AppError::InvalidInput("invalid page cursor".into());
    let (order, rest) = cursor.split_once('|').ok_or_else(invalid)?;
    let order = match order {
        "n" => TimelineOrder::Newest,
        "o" => TimelineOrder::Oldest,
        "m" => TimelineOrder::Manual,
        _ => return Err(invalid()),
    };
    if order != expected {
        return Err(AppError::InvalidInput(
            "the page cursor belongs to another sort order".into(),
        ));
    }
    let (key, id) = rest.split_once('|').ok_or_else(invalid)?;
    if order == TimelineOrder::Manual {
        key.parse::<i64>().map_err(|_| invalid())?;
    } else {
        CaptureTime::parse_local(key).ok_or_else(invalid)?;
    }
    let id: AssetId = id.parse().map_err(|_| invalid())?;
    Ok((key.to_owned(), id.to_string()))
}

fn gps(metadata: &ExtractedMetadata) -> (Option<f64>, Option<f64>) {
    match metadata.gps {
        Some((lat, lon)) if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => (Some(lat), Some(lon)),
        _ => (None, None),
    }
}

#[async_trait]
impl CatalogRepository for Catalog {
    async fn pair_live_photos(&self, library: LibraryId) -> AppResult<u64> {
        super::pairs::pair_live_photos(&self.pool, library).await
    }

    fn snapshot_file(&self) -> &'static str {
        match DIALECT {
            Dialect::Sqlite => imgstow_application::backup::CATALOG_FILE,
            Dialect::Postgres => imgstow_application::backup::PG_CATALOG_FILE,
        }
    }

    async fn shutdown(&self) {
        Catalog::close(self).await;
    }

    fn round_trips(&self) -> u64 {
        self.round_trips.load(std::sync::atomic::Ordering::Relaxed)
    }

    async fn create_library(&self, library: &Library) -> AppResult<()> {
        sqlx::query("INSERT INTO libraries (id, name, trash_retention_days, created_at) VALUES ($1, $2, $3, $4)")
            .bind(library.id.to_string())
            .bind(&library.name)
            .bind(i64::from(library.trash_retention_days))
            .bind(ts(library.created_at))
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_libraries(&self) -> AppResult<Vec<Library>> {
        let rows =
            sqlx::query("SELECT id, name, trash_retention_days, created_at FROM libraries ORDER BY created_at, id")
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(Library {
                    id: get_id(row, "id")?,
                    name: get(row, "name")?,
                    trash_retention_days: retention(row)?,
                    created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
                    role: None,
                })
            })
            .collect()
    }

    async fn get_library(&self, id: LibraryId) -> AppResult<Option<Library>> {
        let row = sqlx::query("SELECT id, name, trash_retention_days, created_at FROM libraries WHERE id = $1")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.map(|row| {
            Ok(Library {
                id: get_id(&row, "id")?,
                name: get(&row, "name")?,
                trash_retention_days: retention(&row)?,
                created_at: parse_ts("created_at", &get::<String>(&row, "created_at")?)?,
                role: None,
            })
        })
        .transpose()
    }

    async fn insert_storage_root(&self, root: &StorageRoot) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO storage_roots
               (id, library_id, provider, location, display_name, access_mode, availability, created_at, last_scan_at,
                scan_filter, auto_scan_minutes, connection)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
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
        .bind(filter_json(&root.scan_filter)?)
        .bind(root.auto_scan_minutes.map(i64::from))
        .bind(
            root.connection
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(AppError::internal)?,
        )
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_storage_roots(&self, library: LibraryId) -> AppResult<Vec<StorageRoot>> {
        let rows = sqlx::query("SELECT * FROM storage_roots WHERE library_id = $1 ORDER BY created_at, id")
            .bind(library.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.iter().map(root_from_row).collect()
    }

    async fn get_storage_root(&self, id: StorageRootId) -> AppResult<Option<StorageRoot>> {
        let row = sqlx::query("SELECT * FROM storage_roots WHERE id = $1")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.as_ref().map(root_from_row).transpose()
    }

    async fn set_root_availability(&self, id: StorageRootId, availability: Availability) -> AppResult<()> {
        sqlx::query("UPDATE storage_roots SET availability = $2 WHERE id = $1")
            .bind(id.to_string())
            .bind(availability.as_str())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn set_root_scanned(&self, id: StorageRootId, at: OffsetDateTime) -> AppResult<()> {
        sqlx::query("UPDATE storage_roots SET last_scan_at = $2 WHERE id = $1")
            .bind(id.to_string())
            .bind(ts(at))
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn find_location(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<KnownLocation>> {
        let row = sqlx::query(
            "SELECT id, asset_id, size_bytes, modified_at_ns, content_sha256, presence, metadata_version,
                    sidecar_path, sidecar_size, sidecar_modified_ns, last_seen_job
               FROM asset_locations WHERE storage_root_id = $1 AND relative_path = $2",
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
                sidecar: sidecar_from_row(&row)?,
                last_seen_job: get_opt_id(&row, "last_seen_job")?,
            })
        })
        .transpose()
    }

    async fn find_colliding_path(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<String>> {
        sqlx::query_scalar(COLLIDING_PATH)
            .bind(root.to_string())
            .bind(path.collision_key())
            .bind(path.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)
    }

    async fn insert_asset_with_location(&self, asset: &NewAsset, location: &NewLocation, job: JobId) -> AppResult<()> {
        let mut tx = super::convert::write_tx(&self.pool).await?;
        insert_asset_rows(&mut tx, asset, location, job).await?;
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
        sidecar: Option<&SidecarFile>,
    ) -> AppResult<()> {
        let now = now();
        let m = metadata;
        let d = &m.descriptive;
        let (lat, lon) = gps(m);
        let mut tx = super::convert::write_tx(&self.pool).await?;
        let changed = sqlx::query(
            "UPDATE asset_locations
                SET size_bytes = $3, modified_at_ns = $4, content_sha256 = $5, presence = 'present',
                    last_seen_job = $6, updated_at = $7, metadata_version = $8,
                    sidecar_path = $9, sidecar_size = $10, sidecar_modified_ns = $11
              WHERE id = $1 AND asset_id = $2",
        )
        .bind(location.to_string())
        .bind(asset.to_string())
        .bind(count(size_bytes))
        .bind(mtime_ns(modified_at))
        .bind(sha256)
        .bind(job.to_string())
        .bind(&now)
        .bind(i64::from(metadata_version))
        .bind(sidecar.map(|c| c.path.as_str()))
        .bind(sidecar.map(|c| count(c.size_bytes)))
        .bind(sidecar.and_then(|c| mtime_ns(c.modified_at)))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?
        .rows_affected();
        if changed != 1 {
            return Err(AppError::NotFound(format!("location {location} of asset {asset}")));
        }
        sqlx::query(
            "UPDATE assets
                SET kind = $2, format = $3, capture_local = $4, capture_offset = $5, capture_source = $6,
                    capture_sort = $7, width = $8, height = $9, orientation = $10, duration_ms = $11,
                    camera_make = $12, camera_model = $13, lens_model = $14, gps_latitude = $15,
                    gps_longitude = $16, video_codec = $17, audio_codec = $18,
                    revision = revision + 1, updated_at = $19,
                    title = $20, description = $21, creator = $22, copyright = $23, keywords = $24,
                    file_rating = $25, motion_video_bytes = $26
              WHERE id = $1",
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
        .bind(&d.title)
        .bind(&d.description)
        .bind(&d.creator)
        .bind(&d.copyright)
        .bind(keywords_json(&d.keywords))
        .bind(d.rating.map(i64::from))
        .bind(m.motion_video_bytes.map(count))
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
                SET presence = 'present', last_seen_job = $2, size_bytes = $3, modified_at_ns = $4,
                    updated_at = CASE WHEN presence = 'present' AND size_bytes = $3
                                       AND modified_at_ns IS NOT DISTINCT FROM $4 THEN updated_at ELSE $5 END
              WHERE id = $1",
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
            "UPDATE asset_locations SET presence = 'missing', updated_at = $3
              WHERE storage_root_id = $1 AND presence = 'present' AND last_seen_job IS DISTINCT FROM $2",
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
        filter: &TimelineFilter,
        start: &PageStart,
        limit: u32,
    ) -> AppResult<AssetPage> {
        let limit = limit.clamp(1, 1000);
        let newest = filter.order == TimelineOrder::Newest;
        let manual = match (filter.order, filter.album) {
            (TimelineOrder::Manual, Some(album)) => Some(album),
            (TimelineOrder::Manual, None) => {
                return Err(AppError::InvalidInput("the manual order needs an album".into()));
            }
            _ => None,
        };
        let mut query = match manual {
            // The album's items lead, so pages follow its position index.
            Some(album) => {
                let mut q = QueryBuilder::<Db>::new(asset_select!().replace(
                    "FROM assets a ",
                    ", i.position AS album_position FROM album_items i JOIN assets a ON a.id = i.asset_id ",
                ));
                q.push("WHERE i.album_id = ");
                q.push_bind(album.to_string());
                q.push(" AND a.library_id = ");
                q
            }
            None => QueryBuilder::<Db>::new(concat!(asset_select!(), "WHERE a.library_id = ")),
        };
        query.push_bind(library.to_string());
        push_filter(&mut query, filter);
        let mut offset = 0;
        match start {
            PageStart::Beginning => {}
            PageStart::Cursor(cursor) if manual.is_some() => {
                let (position, id) = decode_cursor(cursor, filter.order)?;
                query.push(" AND (i.position, i.asset_id) > (");
                query.push_bind(position.parse::<i64>().unwrap_or(i64::MAX));
                query.push(", ");
                query.push_bind(id);
                query.push(")");
            }
            PageStart::Day { offset: skip, .. } if manual.is_some() => {
                offset = i64::from(*skip);
            }
            PageStart::Cursor(cursor) => {
                let (local, id) = decode_cursor(cursor, filter.order)?;
                // A row value comparison lets SQLite seek in the timeline index.
                query.push(if newest {
                    " AND (a.capture_local, a.id) < ("
                } else {
                    " AND (a.capture_local, a.id) > ("
                });
                query.push_bind(local);
                query.push(", ");
                query.push_bind(id);
                query.push(")");
            }
            PageStart::Day { day, offset: skip } => {
                // 'T' follows the date in every capture_local; '~' sorts after
                // any time, so these bounds select whole days.
                if newest {
                    query.push(" AND a.capture_local < ");
                    query.push_bind(format!("{day}T~"));
                } else {
                    query.push(" AND a.capture_local >= ");
                    query.push_bind(format!("{day}T"));
                }
                offset = i64::from(*skip);
            }
        }
        query.push(order_sql(filter.order));
        query.push(" LIMIT ");
        query.push_bind(i64::from(limit) + 1);
        query.push(" OFFSET ");
        query.push_bind(offset);
        let rows = query.build().fetch_all(&self.pool).await.map_err(db_err)?;
        let has_more = rows.len() > limit as usize;
        let page = &rows[..rows.len().min(limit as usize)];
        let next_cursor = match (has_more, page.last()) {
            (true, Some(last)) => Some(encode_cursor(
                filter.order,
                &if manual.is_some() {
                    get::<i64>(last, "album_position")?.to_string()
                } else {
                    get::<String>(last, "capture_local")?
                },
                &get::<String>(last, "id")?,
            )),
            _ => None,
        };
        let items = page.iter().map(summary_from_row).collect::<AppResult<Vec<_>>>()?;
        let total = match start {
            PageStart::Beginning if filter.is_plain() => {
                Some(self.library_days(library, filter).await?.iter().map(|d| d.count).sum())
            }
            PageStart::Beginning => {
                let mut count = QueryBuilder::<Db>::new("SELECT COUNT(*) FROM assets a WHERE a.library_id = ");
                count.push_bind(library.to_string());
                push_filter(&mut count, filter);
                let n: i64 = count.build_query_scalar().fetch_one(&self.pool).await.map_err(db_err)?;
                Some(ucount("count", n)?)
            }
            _ => None,
        };
        Ok(AssetPage {
            items,
            next_cursor,
            total,
        })
    }

    async fn update_assets(
        &self,
        library: LibraryId,
        items: &[AssetVersion],
        changes: &AssetChanges,
    ) -> AppResult<BatchUpdateResult> {
        let now = now();
        let library_id = library.to_string();
        let mut result = BatchUpdateResult::default();
        let mut tx = super::convert::write_tx(&self.pool).await?;
        // Tags to add exist once per library; created on first use.
        let mut add_ids = Vec::with_capacity(changes.add_tags.len());
        for tag in &changes.add_tags {
            sqlx::query(
                "INSERT INTO tags (id, library_id, path, key, created_at) VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (library_id, key) DO NOTHING",
            )
            .bind(TagId::new().to_string())
            .bind(&library_id)
            .bind(tag.as_str())
            .bind(tag.key())
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            let id: String = sqlx::query_scalar("SELECT id FROM tags WHERE library_id = $1 AND key = $2")
                .bind(&library_id)
                .bind(tag.key())
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
            add_ids.push(id);
        }
        let mut remove_ids = Vec::with_capacity(changes.remove_tags.len());
        for tag in &changes.remove_tags {
            let id: Option<String> = sqlx::query_scalar("SELECT id FROM tags WHERE library_id = $1 AND key = $2")
                .bind(&library_id)
                .bind(tag.key())
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
            remove_ids.extend(id);
        }
        for item in items {
            let id = item.id.to_string();
            // Compare-and-set on the revision: nothing is applied to an asset
            // that changed since the client read it (CAT-06).
            let updated = sqlx::query(
                "UPDATE assets
                    SET rating = COALESCE($1, rating), favorite = COALESCE($2, favorite),
                        flag = COALESCE($3, flag), revision = revision + 1, updated_at = $4
                  WHERE id = $5 AND library_id = $6 AND revision = $7",
            )
            .bind(changes.rating.map(i64::from))
            .bind(changes.favorite)
            .bind(changes.flag.map(Flag::as_str))
            .bind(&now)
            .bind(&id)
            .bind(&library_id)
            .bind(count(item.revision))
            .execute(&mut *tx)
            .await
            .map_err(db_err)?
            .rows_affected();
            let current: Option<i64> =
                sqlx::query_scalar("SELECT revision FROM assets WHERE id = $1 AND library_id = $2")
                    .bind(&id)
                    .bind(&library_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(db_err)?;
            let Some(current) = current else {
                result.missing.push(item.id);
                continue;
            };
            let version = AssetVersion {
                id: item.id,
                revision: ucount("revision", current)?,
            };
            if updated == 0 {
                result.conflicts.push(version);
                continue;
            }
            for tag in &add_ids {
                sqlx::query("INSERT INTO asset_tags (asset_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                    .bind(&id)
                    .bind(tag)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
            for tag in &remove_ids {
                sqlx::query("DELETE FROM asset_tags WHERE asset_id = $1 AND tag_id = $2")
                    .bind(&id)
                    .bind(tag)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
            result.updated.push(version);
        }
        // Tags nobody carries any more disappear (their spelling is not kept).
        for tag in remove_ids.iter().chain(&add_ids) {
            sqlx::query("DELETE FROM tags WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM asset_tags WHERE tag_id = $1)")
                .bind(tag)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(result)
    }

    async fn organisation_snapshot(&self, library: LibraryId) -> AppResult<OrganisationSnapshot> {
        super::exports::organisation_snapshot(&self.pool, library).await
    }
    async fn list_tags(&self, library: LibraryId) -> AppResult<Vec<TagCount>> {
        let rows = sqlx::query(
            "SELECT t.path, COUNT(at.asset_id) AS n FROM tags t
               LEFT JOIN asset_tags at ON at.tag_id = t.id
                AND at.asset_id NOT IN (SELECT x.id FROM assets x WHERE x.library_id = $1 AND x.trashed_at IS NOT NULL)
              WHERE t.library_id = $1 GROUP BY t.id ORDER BY t.key",
        )
        .bind(library.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(TagCount {
                    path: get(row, "path")?,
                    count: ucount("n", get(row, "n")?)?,
                })
            })
            .collect()
    }

    async fn list_albums(&self, library: LibraryId) -> AppResult<Vec<Album>> {
        super::albums::list(&self.pool, library).await
    }

    async fn get_album(&self, id: AlbumId) -> AppResult<Option<Album>> {
        super::albums::get_album(&self.pool, id).await
    }

    async fn insert_album(
        &self,
        library: LibraryId,
        parent: Option<AlbumId>,
        kind: AlbumKind,
        name: &AlbumName,
    ) -> AppResult<AlbumId> {
        super::albums::insert(&self.pool, library, parent, kind, name).await
    }

    async fn update_album(&self, id: AlbumId, update: &AlbumUpdate) -> AppResult<()> {
        super::albums::update(&self.pool, id, update).await
    }

    async fn delete_album(&self, id: AlbumId, revision: u64) -> AppResult<()> {
        super::albums::delete(&self.pool, id, revision).await
    }

    async fn set_trashed(&self, library: LibraryId, ids: &[AssetId], at: Option<OffsetDateTime>) -> AppResult<u64> {
        super::trash::set_trashed(&self.pool, library, ids, at).await
    }

    async fn purge_trashed(&self, library: LibraryId, ids: &[AssetId]) -> AppResult<u64> {
        super::trash::purge(&self.pool, library, ids).await
    }

    async fn trashed_assets(
        &self,
        library: LibraryId,
        before: Option<OffsetDateTime>,
        limit: u32,
    ) -> AppResult<Vec<AssetId>> {
        super::trash::trashed(&self.pool, library, before, limit).await
    }

    async fn set_trash_retention(&self, library: LibraryId, days: u32) -> AppResult<()> {
        super::trash::set_retention(&self.pool, library, days).await
    }

    async fn find_exclusion(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<ExcludedFile>> {
        super::trash::find_exclusion(&self.pool, root, path).await
    }

    async fn remove_exclusion(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<()> {
        super::trash::remove_exclusion(&self.pool, root, path).await
    }

    async fn edit_variants(&self, asset: AssetId) -> AppResult<Vec<imgstow_application::edit::EditVariant>> {
        super::edits::list(&self.pool, asset).await
    }

    async fn edited_variants(&self, assets: &[AssetId]) -> AppResult<Vec<imgstow_application::edit::EditVariant>> {
        super::edits::edited(&self.pool, assets).await
    }

    async fn edit_variant(
        &self,
        variant: imgstow_domain::EditVariantId,
    ) -> AppResult<Option<imgstow_application::edit::EditVariant>> {
        super::edits::by_id(&self.pool, variant).await
    }

    async fn create_edit_variant(
        &self,
        asset: AssetId,
        name: &str,
        recipe: Option<&imgstow_domain::EditRecipe>,
        max_variants: usize,
    ) -> AppResult<imgstow_application::edit::EditVariant> {
        super::edits::create(&self.pool, asset, name, recipe, max_variants).await
    }

    async fn save_edit(
        &self,
        variant: imgstow_domain::EditVariantId,
        revision: u64,
        recipe: &imgstow_domain::EditRecipe,
        max_revisions: u32,
    ) -> AppResult<imgstow_application::edit::EditVariant> {
        super::edits::save(&self.pool, variant, revision, recipe, max_revisions).await
    }

    async fn step_edit(
        &self,
        variant: imgstow_domain::EditVariantId,
        revision: u64,
        step: imgstow_application::edit::EditStep,
    ) -> AppResult<imgstow_application::edit::EditVariant> {
        super::edits::step(&self.pool, variant, revision, step).await
    }

    async fn rename_edit_variant(
        &self,
        variant: imgstow_domain::EditVariantId,
        revision: u64,
        name: &str,
    ) -> AppResult<imgstow_application::edit::EditVariant> {
        super::edits::rename(&self.pool, variant, revision, name).await
    }

    async fn delete_edit_variant(&self, variant: imgstow_domain::EditVariantId, revision: u64) -> AppResult<AssetId> {
        super::edits::delete(&self.pool, variant, revision).await
    }

    async fn edit_history(
        &self,
        variant: imgstow_domain::EditVariantId,
    ) -> AppResult<Vec<imgstow_application::edit::EditRevision>> {
        super::edits::history(&self.pool, variant).await
    }

    async fn pending_sidecars(
        &self,
        assets: Option<&[AssetId]>,
        limit: u32,
    ) -> AppResult<Vec<imgstow_application::model::PendingSidecar>> {
        let mut sql = String::from(
            "SELECT l.id, l.asset_id, l.storage_root_id, l.relative_path,
                    l.sidecar_path, l.sidecar_size, l.sidecar_modified_ns
               FROM asset_locations l
               JOIN assets a ON a.id = l.asset_id
              -- Roots first: libraries without managed folders read no file rows.
              WHERE l.storage_root_id IN (SELECT id FROM storage_roots
                                           WHERE access_mode = 'read_write' AND availability != 'offline')
                AND l.presence = 'present'
                AND (l.xmp_revision IS NULL OR l.xmp_revision != a.revision)",
        );
        if let Some(ids) = assets {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            sql.push_str(concat!(" AND l.asset_id IN (", json_texts!("$2"), ")"));
        }
        sql.push_str(" LIMIT $1");
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(i64::from(limit));
        if let Some(ids) = assets {
            let json = serde_json::to_string(&ids.iter().map(ToString::to_string).collect::<Vec<_>>())
                .map_err(|e| AppError::Internal(e.to_string()))?;
            query = query.bind(json);
        }
        let rows = query.fetch_all(&self.pool).await.map_err(db_err)?;
        rows.iter()
            .map(|row| {
                let raw: String = get(row, "relative_path")?;
                Ok(imgstow_application::model::PendingSidecar {
                    location: get_id(row, "id")?,
                    asset: get_id(row, "asset_id")?,
                    root: get_id(row, "storage_root_id")?,
                    path: RelativeMediaPath::new(raw.clone()).map_err(|_| corrupt("relative_path", raw))?,
                    sidecar: sidecar_from_row(row)?,
                })
            })
            .collect()
    }

    async fn finish_sidecar(&self, location: LocationId, revision: u64, error: Option<&str>) -> AppResult<()> {
        sqlx::query("UPDATE asset_locations SET xmp_revision = $2, xmp_error = $3 WHERE id = $1")
            .bind(location.to_string())
            .bind(count(revision))
            .bind(error)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn edit_presets(&self) -> AppResult<Vec<imgstow_application::preset::EditPreset>> {
        super::presets::list(&self.pool).await
    }

    async fn edit_preset(
        &self,
        id: imgstow_domain::EditPresetId,
    ) -> AppResult<Option<imgstow_application::preset::EditPreset>> {
        super::presets::get_one(&self.pool, id).await
    }

    async fn create_edit_preset(
        &self,
        name: &str,
        recipe: &imgstow_domain::EditRecipe,
        max_presets: usize,
    ) -> AppResult<imgstow_application::preset::EditPreset> {
        super::presets::create(&self.pool, name, recipe, max_presets).await
    }

    async fn update_edit_preset(
        &self,
        id: imgstow_domain::EditPresetId,
        revision: u64,
        name: Option<&str>,
        recipe: Option<&imgstow_domain::EditRecipe>,
    ) -> AppResult<imgstow_application::preset::EditPreset> {
        super::presets::update(&self.pool, id, revision, name, recipe).await
    }

    async fn delete_edit_preset(&self, id: imgstow_domain::EditPresetId, revision: u64) -> AppResult<()> {
        super::presets::delete(&self.pool, id, revision).await
    }

    async fn map_clusters(&self, library: LibraryId, filter: &TimelineFilter, cell: f64) -> AppResult<Vec<MapCluster>> {
        // Cells are counted from the south-west corner of the world, so the
        // truncating cast is a floor (PostgreSQL rounds, hence FLOOR there).
        // SQLite returns the bare `a.id` of the row with the newest capture
        // time for each cell; PostgreSQL takes the first of the ordered ids.
        let postgres = DIALECT == Dialect::Postgres;
        let mut query = QueryBuilder::<Db>::new(
            "SELECT g.cy, g.cx, g.n, g.lat, g.lon, g.id,
                    (SELECT CASE WHEN v.edited = TRUE THEN v.id || '-' || v.revision END FROM edit_variants v
                      WHERE v.asset_id = g.id ORDER BY v.updated_at DESC, v.id DESC LIMIT 1)
               FROM (SELECT ",
        );
        query.push(if postgres {
            "CAST(FLOOR((a.gps_latitude + 90.0) / "
        } else {
            "CAST((a.gps_latitude + 90.0) / "
        });
        query.push_bind(cell);
        query.push(if postgres {
            ") AS BIGINT) AS cy, CAST(FLOOR((a.gps_longitude + 180.0) / "
        } else {
            " AS INTEGER) AS cy, CAST((a.gps_longitude + 180.0) / "
        });
        query.push_bind(cell);
        query.push(if postgres {
            ") AS BIGINT) AS cx,"
        } else {
            " AS INTEGER) AS cx,"
        });
        query.push(
            " COUNT(*) AS n, AVG(a.gps_latitude) AS lat, AVG(a.gps_longitude) AS lon,
                    MAX(a.capture_sort) AS newest, ",
        );
        query.push(if postgres {
            "(array_agg(a.id ORDER BY a.capture_sort DESC, a.id DESC))[1]"
        } else {
            "a.id"
        });
        query.push(
            " AS id
               FROM assets a WHERE a.library_id = ",
        );
        query.push_bind(library.to_string());
        query.push(" AND a.gps_latitude IS NOT NULL AND a.gps_longitude IS NOT NULL");
        push_filter(&mut query, filter);
        query.push(" GROUP BY cy, cx) g");
        let rows: Vec<(i64, i64, i64, f64, f64, String, Option<String>)> =
            query.build_query_as().fetch_all(&self.pool).await.map_err(db_err)?;
        rows.into_iter()
            .map(|(cy, cx, n, lat, lon, id, edit)| {
                let south = (cy as f64 * cell - 90.0).max(-90.0);
                let west = (cx as f64 * cell - 180.0).max(-180.0);
                Ok(MapCluster {
                    latitude: lat,
                    longitude: lon,
                    count: ucount("count", n)?,
                    asset: id.parse().map_err(|_| corrupt("assets.id", &id))?,
                    edit,
                    area: format!(
                        "{:.6},{:.6},{:.6},{:.6}",
                        south,
                        west,
                        (south + cell).min(90.0),
                        (west + cell).min(180.0)
                    ),
                })
            })
            .collect()
    }

    async fn map_counts(&self, library: LibraryId, filter: &TimelineFilter) -> AppResult<(u64, u64)> {
        let mut query = QueryBuilder::<Db>::new(
            "SELECT COALESCE(SUM(CASE WHEN a.gps_latitude IS NOT NULL AND a.gps_longitude IS NOT NULL THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN a.gps_latitude IS NULL OR a.gps_longitude IS NULL THEN 1 ELSE 0 END), 0)
               FROM assets a WHERE a.library_id = ",
        );
        query.push_bind(library.to_string());
        let filter = TimelineFilter {
            area: None,
            ..filter.clone()
        };
        push_filter(&mut query, &filter);
        let (located, unlocated): (i64, i64) = query.build_query_as().fetch_one(&self.pool).await.map_err(db_err)?;
        Ok((ucount("located", located)?, ucount("unlocated", unlocated)?))
    }

    async fn server_setting(&self, key: &str) -> AppResult<Option<String>> {
        sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)
    }

    async fn put_server_setting(&self, key: &str, value: &str) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO server_settings (key, value, updated_at) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn unhashed_photos(&self, from: &str, limit: u32) -> AppResult<Vec<UnhashedPhoto>> {
        super::similar::unhashed(&self.pool, from, limit).await
    }
    async fn put_perceptual_hash(
        &self,
        library: LibraryId,
        sha256: &str,
        result: Result<u64, &str>,
        generator: &str,
    ) -> AppResult<()> {
        super::similar::put(&self.pool, library, sha256, result, generator).await
    }
    async fn similar_candidates(&self, library: LibraryId) -> AppResult<Vec<SimilarCandidate>> {
        super::similar::candidates(&self.pool, library).await
    }
    async fn similar_progress(&self, library: LibraryId) -> AppResult<SimilarProgress> {
        super::similar::progress(&self.pool, library).await
    }
    async fn similar_ignored(&self, library: LibraryId) -> AppResult<std::collections::HashSet<String>> {
        super::similar::ignored(&self.pool, library).await
    }
    async fn set_similar_ignored(&self, library: LibraryId, contents: &[String], ignored: bool) -> AppResult<()> {
        super::similar::set_ignored(&self.pool, library, contents, ignored).await
    }
    async fn duplicate_summary(&self, library: LibraryId) -> AppResult<DuplicateSummary> {
        super::duplicates::summary(&self.pool, library).await
    }
    async fn duplicate_groups(
        &self,
        library: LibraryId,
        after: Option<(u64, String)>,
        limit: u32,
        ignored: bool,
    ) -> AppResult<Vec<DuplicateKey>> {
        super::duplicates::groups(&self.pool, library, after, limit, ignored).await
    }
    async fn set_duplicate_ignored(&self, library: LibraryId, sha256: &str, ignored: bool) -> AppResult<()> {
        super::duplicates::set_ignored(&self.pool, library, sha256, ignored).await
    }
    async fn resolve_duplicates(
        &self,
        library: LibraryId,
        sha256: &str,
        keep: AssetId,
        trash: &[AssetId],
        merge: bool,
        at: OffsetDateTime,
    ) -> AppResult<u64> {
        super::duplicates::resolve(&self.pool, library, sha256, keep, trash, merge, at).await
    }

    async fn insert_export(&self, export: &Export) -> AppResult<()> {
        super::exports::insert(&self.pool, export).await
    }
    async fn get_export(&self, id: ExportId) -> AppResult<Option<Export>> {
        super::exports::get_one(&self.pool, id).await
    }
    async fn list_exports(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Export>> {
        super::exports::list(&self.pool, library, limit).await
    }
    async fn exports_with_status(&self, status: ExportStatus) -> AppResult<Vec<Export>> {
        super::exports::with_status(&self.pool, status).await
    }
    async fn update_export(&self, export: &Export) -> AppResult<()> {
        super::exports::update(&self.pool, export).await
    }
    async fn count_export_assets(&self, library: LibraryId, include_trashed: bool) -> AppResult<u64> {
        super::exports::count_assets(&self.pool, library, include_trashed).await
    }
    async fn export_assets(
        &self,
        library: LibraryId,
        include_trashed: bool,
        after: Option<AssetId>,
        limit: u32,
    ) -> AppResult<Vec<ExportAssetRow>> {
        super::exports::assets(&self.pool, library, include_trashed, after, limit).await
    }

    async fn insert_import(&self, import: &Import) -> AppResult<()> {
        super::imports::insert(&self.pool, import).await
    }
    async fn get_import(&self, id: ImportId) -> AppResult<Option<Import>> {
        super::imports::get_import(&self.pool, id).await
    }
    async fn list_imports(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Import>> {
        super::imports::list(&self.pool, library, limit).await
    }
    async fn imports_with_status(&self, status: &[ImportStatus]) -> AppResult<Vec<Import>> {
        super::imports::with_status(&self.pool, status).await
    }
    async fn set_import_status(
        &self,
        id: ImportId,
        status: ImportStatus,
        plan_job: Option<JobId>,
        copy_job: Option<JobId>,
        message: Option<&str>,
    ) -> AppResult<()> {
        super::imports::set_status(&self.pool, id, status, plan_job, copy_job, message).await
    }
    async fn clear_import_items(&self, id: ImportId) -> AppResult<()> {
        super::imports::clear_items(&self.pool, id).await
    }
    async fn insert_import_items(&self, id: ImportId, items: &[NewImportItem]) -> AppResult<()> {
        super::imports::insert_items(&self.pool, id, items).await
    }
    async fn list_import_items(
        &self,
        id: ImportId,
        action: Option<ImportAction>,
        after: Option<u64>,
        limit: u32,
    ) -> AppResult<Vec<ImportItem>> {
        super::imports::list_items(&self.pool, id, action, after, limit).await
    }
    async fn pending_import_items(&self, id: ImportId, after: Option<u64>, limit: u32) -> AppResult<Vec<JournalItem>> {
        super::imports::pending_items(&self.pool, id, after, limit).await
    }
    async fn set_import_item_state(
        &self,
        id: ImportId,
        seq: u64,
        state: ImportItemState,
        message: Option<&str>,
    ) -> AppResult<()> {
        super::imports::set_item_state(&self.pool, id, seq, state, message).await
    }
    async fn retarget_import_item(&self, id: ImportId, seq: u64, target: &RelativeMediaPath) -> AppResult<()> {
        super::imports::retarget(&self.pool, id, seq, target).await
    }
    async fn skip_import_item(&self, id: ImportId, seq: u64, duplicate_of: AssetId) -> AppResult<()> {
        super::imports::skip(&self.pool, id, seq, duplicate_of).await
    }
    async fn commit_import_item(
        &self,
        id: ImportId,
        seq: u64,
        asset: &NewAsset,
        location: &NewLocation,
        job: JobId,
    ) -> AppResult<()> {
        super::imports::commit_item(&self.pool, id, seq, asset, location, job).await
    }
    async fn import_summary(&self, id: ImportId) -> AppResult<ImportSummary> {
        super::imports::summary(&self.pool, id).await
    }
    async fn asset_with_content(&self, library: LibraryId, sha256: &str) -> AppResult<Option<AssetId>> {
        super::imports::asset_with_content(&self.pool, library, sha256).await
    }
    async fn target_taken(
        &self,
        root: StorageRootId,
        path: &RelativeMediaPath,
        except: Option<ImportId>,
    ) -> AppResult<bool> {
        super::imports::target_taken(&self.pool, root, path, except).await
    }

    async fn set_import_media_root(&self, id: ImportId, root: &str) -> AppResult<()> {
        super::imports::set_media_root(&self.pool, id, root).await
    }
    async fn set_import_trashed(&self, id: ImportId, trashed: u64) -> AppResult<()> {
        super::imports::set_trashed(&self.pool, id, trashed).await
    }
    async fn insert_import_takeout(
        &self,
        id: ImportId,
        items: &[imgstow_application::takeout::TakeoutItem],
    ) -> AppResult<()> {
        super::imports::insert_takeout(&self.pool, id, items).await
    }
    async fn import_takeout_item(
        &self,
        id: ImportId,
        seq: u64,
    ) -> AppResult<Option<imgstow_application::takeout::TakeoutItem>> {
        super::imports::takeout_item(&self.pool, id, seq).await
    }
    async fn import_takeout_effects(
        &self,
        id: ImportId,
    ) -> AppResult<Vec<imgstow_application::takeout::TakeoutEffect>> {
        super::imports::takeout_effects(&self.pool, id).await
    }
    async fn set_offline_pins(
        &self,
        library: LibraryId,
        assets: &[AssetId],
        albums: &[AlbumId],
        pinned: bool,
    ) -> AppResult<()> {
        super::offline::set_pins(&self.pool, library, assets, albums, pinned).await
    }
    async fn offline_wanted(
        &self,
        library: Option<LibraryId>,
    ) -> AppResult<Vec<imgstow_application::offline::OfflineWanted>> {
        super::offline::wanted(&self.pool, library).await
    }
    async fn pinned_albums(&self, library: LibraryId) -> AppResult<Vec<AlbumId>> {
        super::offline::pinned_albums(&self.pool, library).await
    }
    async fn libraries_with_pins(&self) -> AppResult<Vec<LibraryId>> {
        super::offline::libraries_with_pins(&self.pool).await
    }
    async fn offline_state(&self, asset: AssetId) -> AppResult<imgstow_application::offline::OfflineState> {
        super::offline::state(&self.pool, asset).await
    }
    async fn offline_original(&self, asset: AssetId) -> AppResult<Option<(LibraryId, String, MediaFormat)>> {
        super::offline::original(&self.pool, asset).await
    }
    async fn record_offline_copy(&self, sha256: &str, size_bytes: u64) -> AppResult<()> {
        super::offline::record(&self.pool, sha256, size_bytes).await
    }
    async fn forget_offline_copy(&self, sha256: &str) -> AppResult<()> {
        super::offline::forget(&self.pool, sha256).await
    }
    async fn offline_copies(&self) -> AppResult<Vec<String>> {
        super::offline::copies(&self.pool).await
    }
    async fn transfer_sources(
        &self,
        library: LibraryId,
        target: StorageRootId,
        assets: Option<&[AssetId]>,
        from_root: Option<StorageRootId>,
    ) -> AppResult<Vec<imgstow_application::transfer::TransferSource>> {
        super::transfers::sources(&self.pool, library, target, assets, from_root).await
    }
    async fn insert_transfer(
        &self,
        transfer: &imgstow_application::transfer::Transfer,
        items: &[imgstow_application::transfer::TransferItem],
    ) -> AppResult<()> {
        super::transfers::insert(&self.pool, transfer, items).await
    }
    async fn get_transfer(&self, id: TransferId) -> AppResult<Option<imgstow_application::transfer::Transfer>> {
        super::transfers::get_one(&self.pool, id).await
    }
    async fn list_transfers(
        &self,
        library: LibraryId,
        limit: u32,
    ) -> AppResult<Vec<imgstow_application::transfer::Transfer>> {
        super::transfers::list(&self.pool, library, limit).await
    }
    async fn transfers_with_status(
        &self,
        status: imgstow_application::transfer::TransferStatus,
    ) -> AppResult<Vec<imgstow_application::transfer::Transfer>> {
        super::transfers::with_status(&self.pool, status).await
    }
    async fn set_transfer_status(
        &self,
        id: TransferId,
        status: imgstow_application::transfer::TransferStatus,
        job: Option<JobId>,
        message: Option<&str>,
    ) -> AppResult<()> {
        super::transfers::set_status(&self.pool, id, status, job, message).await
    }
    async fn pending_transfer_items(
        &self,
        id: TransferId,
        after: Option<u64>,
        limit: u32,
    ) -> AppResult<Vec<imgstow_application::transfer::TransferItem>> {
        super::transfers::pending_items(&self.pool, id, after, limit).await
    }
    async fn set_transfer_item_state(
        &self,
        id: TransferId,
        seq: u64,
        state: imgstow_application::transfer::TransferItemState,
        message: Option<&str>,
    ) -> AppResult<()> {
        super::transfers::set_item_state(&self.pool, id, seq, state, message).await
    }
    async fn retarget_transfer_item(&self, id: TransferId, seq: u64, target: &RelativeMediaPath) -> AppResult<()> {
        super::transfers::retarget_item(&self.pool, id, seq, target).await
    }
    async fn commit_transfer_item(
        &self,
        id: TransferId,
        seq: u64,
        location: &NewLocation,
        job: JobId,
    ) -> AppResult<()> {
        super::transfers::commit_item(&self.pool, id, seq, location, job).await
    }
    async fn clean_transfer_item(&self, id: TransferId, seq: u64, source: LocationId) -> AppResult<()> {
        super::transfers::clean_item(&self.pool, id, seq, source).await
    }

    async fn list_smart_albums(&self, library: LibraryId) -> AppResult<Vec<SmartAlbum>> {
        super::smart::list(&self.pool, library).await
    }

    async fn get_smart_album(&self, id: SmartAlbumId) -> AppResult<Option<SmartAlbum>> {
        super::smart::get_smart(&self.pool, id).await
    }

    async fn insert_smart_album(
        &self,
        library: LibraryId,
        name: &AlbumName,
        rule: &SmartRule,
    ) -> AppResult<SmartAlbumId> {
        super::smart::insert(&self.pool, library, name, rule).await
    }

    async fn update_smart_album(&self, id: SmartAlbumId, update: &SmartAlbumUpdate) -> AppResult<()> {
        super::smart::update(&self.pool, id, update).await
    }

    async fn delete_smart_album(&self, id: SmartAlbumId, revision: u64) -> AppResult<()> {
        super::smart::delete(&self.pool, id, revision).await
    }

    async fn facets(&self, library: LibraryId, limit: u32) -> AppResult<Facets> {
        super::smart::facets(&self.pool, library, limit).await
    }

    async fn album_orders(
        &self,
        library: LibraryId,
        include_trashed: bool,
    ) -> AppResult<std::collections::HashMap<AlbumId, Vec<AssetId>>> {
        super::albums::orders(&self.pool, library, include_trashed).await
    }

    async fn reorder_album_items(&self, id: AlbumId, change: &AlbumReorder) -> AppResult<u64> {
        super::albums::reorder(&self.pool, id, change).await
    }

    async fn change_album_items(
        &self,
        library: LibraryId,
        album: AlbumId,
        add: &[AssetId],
        remove: &[AssetId],
    ) -> AppResult<AlbumItemsResult> {
        super::albums::change_items(&self.pool, library, album, add, remove).await
    }

    async fn timeline_days(&self, library: LibraryId, filter: &TimelineFilter) -> AppResult<Vec<DayCount>> {
        if filter.is_plain() {
            return self.library_days(library, filter).await;
        }
        if filter.order == TimelineOrder::Manual {
            // One group without a date: the album in its own order.
            let mut count = QueryBuilder::<Db>::new("SELECT COUNT(*) FROM assets a WHERE a.library_id = ");
            count.push_bind(library.to_string());
            push_filter(&mut count, filter);
            let n: i64 = count.build_query_scalar().fetch_one(&self.pool).await.map_err(db_err)?;
            let count = ucount("count", n)?;
            return Ok(if count == 0 {
                Vec::new()
            } else {
                vec![DayCount {
                    day: String::new(),
                    count,
                }]
            });
        }
        let mut query = QueryBuilder::<Db>::new(
            "SELECT substr(a.capture_local, 1, 10) AS day, COUNT(*) AS n FROM assets a WHERE a.library_id = ",
        );
        query.push_bind(library.to_string());
        push_filter(&mut query, filter);
        query.push(match filter.order {
            TimelineOrder::Newest => " GROUP BY day ORDER BY day DESC",
            TimelineOrder::Oldest | TimelineOrder::Manual => " GROUP BY day ORDER BY day ASC",
        });
        let rows = query.build().fetch_all(&self.pool).await.map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(DayCount {
                    day: get(row, "day")?,
                    count: ucount("n", get(row, "n")?)?,
                })
            })
            .collect()
    }

    async fn folder_counts(&self, root: StorageRootId) -> AppResult<Vec<FolderCount>> {
        let rows = sqlx::query(
            "SELECT parent_path, COUNT(*) AS n FROM asset_locations
              WHERE storage_root_id = $1 AND presence = 'present'
                AND asset_id NOT IN (SELECT x.id FROM assets x
                  WHERE x.library_id = (SELECT library_id FROM storage_roots WHERE id = $1)
                    AND (x.trashed_at IS NOT NULL OR x.paired_photo_id IS NOT NULL))
              GROUP BY parent_path",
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
        let Some(row) = sqlx::query(concat!(asset_select!(), "WHERE a.id = $1"))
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
                    l.presence, r.availability, r.access_mode, l.sidecar_path,
                    CASE WHEN r.access_mode = 'read_only' THEN 'catalog_only'
                         WHEN l.xmp_revision IS NULL OR l.xmp_revision != a.revision THEN 'pending'
                         WHEN l.xmp_error IS NOT NULL THEN 'failed'
                         ELSE 'current' END AS sidecar_state,
                    l.xmp_error
               FROM asset_locations l JOIN storage_roots r ON r.id = l.storage_root_id
               JOIN assets a ON a.id = l.asset_id
              WHERE l.asset_id = $1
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
                    sidecar_path: get(l, "sidecar_path")?,
                    sidecar_state: get_enum(l, "sidecar_state", |v| match v {
                        "catalog_only" => Some(SidecarState::CatalogOnly),
                        "pending" => Some(SidecarState::Pending),
                        "failed" => Some(SidecarState::Failed),
                        "current" => Some(SidecarState::Current),
                        _ => None,
                    })?,
                    sidecar_error: get(l, "xmp_error")?,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        let tags: Vec<String> = sqlx::query_scalar(
            "SELECT t.path FROM asset_tags at JOIN tags t ON t.id = at.tag_id
              WHERE at.asset_id = $1 ORDER BY t.key",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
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
            video: None,
            live_video: get::<Option<String>>(&row, "live_video_id")?
                .map(|v| v.parse().map_err(|_| corrupt("live_video_id", v)))
                .transpose()?,
            motion_video_bytes: get_u64(&row, "motion_video_bytes")?,
            title: get(&row, "title")?,
            description: get(&row, "description")?,
            creator: get(&row, "creator")?,
            copyright: get(&row, "copyright")?,
            keywords: keywords_from_json(get(&row, "keywords")?)?,
            file_rating: get::<Option<i64>>(&row, "file_rating")?
                .map(|r| i8::try_from(r).map_err(|_| corrupt("file_rating", r.to_string())))
                .transpose()?,
            locations,
            tags,
            albums: super::albums::albums_of(&self.pool, id).await?,
            offline: Default::default(),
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
              WHERE l.asset_id = $1 AND l.presence = 'present' AND r.availability <> 'offline'
              ORDER BY (r.availability = 'online') DESC, (r.provider = 'filesystem') DESC, l.id LIMIT 1",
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
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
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
        sqlx::query(concat!(
            "UPDATE jobs
                SET status = CASE WHEN status = 'queued' THEN 'running' ELSE status END,
                    discovered = $2, processed = $3, added = $4, updated = $5, unchanged = $6, missing = $7,
                    error_count = ",
            greatest!(),
            "(error_count, $8), warning_count = ",
            greatest!(),
            "(warning_count, $9)
              WHERE id = $1 AND status IN ('queued', 'running')",
        ))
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
        let changed = sqlx::query(concat!(
            "UPDATE jobs
                SET status = $2, discovered = $3, processed = $4, added = $5, updated = $6, unchanged = $7,
                    missing = $8, error_count = ",
            greatest!(),
            "(error_count, $9), warning_count = ",
            greatest!(),
            "(warning_count, $10),
                    message = $11, finished_at = $12
              WHERE id = $1 AND status IN ('queued', 'running')",
        ))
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
        let mut tx = super::convert::write_tx(&self.pool).await?;
        sqlx::query("INSERT INTO job_issues (job_id, severity, item, message, created_at) VALUES ($1, $2, $3, $4, $5)")
            .bind(id.to_string())
            .bind(severity.as_str())
            .bind(item)
            .bind(message)
            .bind(now())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let query = match severity {
            IssueSeverity::Warning => "UPDATE jobs SET warning_count = warning_count + 1 WHERE id = $1",
            IssueSeverity::Error => "UPDATE jobs SET error_count = error_count + 1 WHERE id = $1",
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
        let row = sqlx::query("SELECT * FROM jobs WHERE id = $1")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.as_ref().map(job_from_row).transpose()
    }

    async fn list_job_issues(&self, id: JobId, limit: u32) -> AppResult<Vec<JobItemIssue>> {
        let rows = sqlx::query("SELECT severity, item, message FROM job_issues WHERE job_id = $1 ORDER BY id LIMIT $2")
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
        let rows = sqlx::query("SELECT * FROM jobs WHERE library_id = $1 ORDER BY created_at DESC, id DESC LIMIT $2")
            .bind(library.to_string())
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.iter().map(job_from_row).collect()
    }

    async fn set_scan_filter(&self, root: StorageRootId, filter: &imgstow_domain::ScanFilter) -> AppResult<()> {
        let changed = sqlx::query("UPDATE storage_roots SET scan_filter = $2 WHERE id = $1")
            .bind(root.to_string())
            .bind(filter_json(filter)?)
            .execute(&self.pool)
            .await
            .map_err(db_err)?
            .rows_affected();
        if changed == 0 {
            return Err(AppError::NotFound(format!("storage root {root}")));
        }
        Ok(())
    }

    async fn set_auto_scan(&self, root: StorageRootId, minutes: Option<u32>) -> AppResult<()> {
        let changed = sqlx::query("UPDATE storage_roots SET auto_scan_minutes = $2 WHERE id = $1")
            .bind(root.to_string())
            .bind(minutes.map(i64::from))
            .execute(&self.pool)
            .await
            .map_err(db_err)?
            .rows_affected();
        if changed == 0 {
            return Err(AppError::NotFound(format!("storage root {root}")));
        }
        Ok(())
    }

    async fn auto_scan_roots(&self) -> AppResult<Vec<StorageRoot>> {
        let rows =
            sqlx::query("SELECT * FROM storage_roots WHERE auto_scan_minutes IS NOT NULL ORDER BY created_at, id")
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        rows.iter().map(root_from_row).collect()
    }

    async fn managed_copies(&self, library: LibraryId, ids: Option<&[AssetId]>) -> AppResult<Vec<ManagedCopy>> {
        super::trash::managed_copies(&self.pool, library, ids).await
    }

    async fn purge_preview(&self, library: LibraryId, ids: Option<&[AssetId]>) -> AppResult<PurgePreview> {
        super::trash::purge_preview(&self.pool, library, ids).await
    }

    async fn plan_file_deletions(&self, library: LibraryId, copies: &[ManagedCopy]) -> AppResult<Vec<i64>> {
        super::trash::plan_file_deletions(&self.pool, library, copies).await
    }

    async fn finish_file_deletion(&self, id: i64, state: &str, message: Option<&str>) -> AppResult<()> {
        super::trash::finish_file_deletion(&self.pool, id, state, message).await
    }

    async fn root_files(&self, root: StorageRootId, after: Option<&str>, limit: u32) -> AppResult<Vec<CatalogedFile>> {
        super::integrity::root_files(&self.pool, root, after, limit).await
    }

    async fn other_copy(
        &self,
        library: LibraryId,
        sha256: &str,
        except: LocationId,
    ) -> AppResult<Option<(String, String)>> {
        super::integrity::other_copy(&self.pool, library, sha256, except).await
    }

    async fn insert_findings(&self, job: JobId, findings: &[IntegrityFinding]) -> AppResult<()> {
        super::integrity::insert_findings(&self.pool, job, findings).await
    }

    async fn findings(&self, job: JobId, kind: Option<FindingKind>, limit: u32) -> AppResult<Vec<IntegrityFinding>> {
        super::integrity::findings(&self.pool, job, kind, limit).await
    }

    async fn finding_counts(&self, job: JobId) -> AppResult<Vec<FindingCount>> {
        super::integrity::finding_counts(&self.pool, job).await
    }

    async fn quick_check(&self) -> AppResult<Vec<String>> {
        Catalog::quick_check(self).await
    }

    async fn file_deletions(&self, library: LibraryId, limit: u32) -> AppResult<Vec<FileDeletionEntry>> {
        super::trash::file_deletions(&self.pool, library, limit).await
    }

    async fn close_open_file_deletions(&self, message: &str) -> AppResult<u64> {
        super::trash::close_open_file_deletions(&self.pool, message).await
    }

    async fn original_bytes(&self, library: LibraryId, include_trashed: bool) -> AppResult<u64> {
        let total: i64 = sqlx::query_scalar(
            "SELECT CAST(COALESCE(SUM(size), 0) AS BIGINT) FROM (
                SELECT MAX(l.size_bytes) AS size
                  FROM assets a JOIN asset_locations l ON l.asset_id = a.id
                 WHERE a.library_id = $1 AND ($2 OR a.trashed_at IS NULL) AND l.presence = 'present'
                 GROUP BY a.id)",
        )
        .bind(library.to_string())
        .bind(include_trashed)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        ucount("original bytes", total)
    }

    async fn latest_scan_job(&self, root: StorageRootId) -> AppResult<Option<Job>> {
        let row = sqlx::query(
            "SELECT * FROM jobs WHERE storage_root_id = $1 AND kind = 'scan' ORDER BY created_at DESC, id DESC LIMIT 1",
        )
        .bind(root.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.as_ref().map(job_from_row).transpose()
    }

    async fn close_paused_job(&self, id: JobId, message: &str) -> AppResult<()> {
        sqlx::query("UPDATE jobs SET status = 'cancelled', message = $2 WHERE id = $1 AND status = 'paused'")
            .bind(id.to_string())
            .bind(message)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn reopen_job(&self, id: JobId) -> AppResult<()> {
        let changed = sqlx::query(
            "UPDATE jobs SET status = 'running', finished_at = NULL, message = NULL
              WHERE id = $1 AND status IN ('paused', 'interrupted')",
        )
        .bind(id.to_string())
        .execute(&self.pool)
        .await
        .map_err(db_err)?
        .rows_affected();
        if changed == 0 {
            return Err(AppError::Conflict(
                "only a paused or interrupted job can be resumed".into(),
            ));
        }
        Ok(())
    }

    async fn unseen_locations(&self, root: StorageRootId, job: JobId) -> AppResult<Vec<(LocationId, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, relative_path FROM asset_locations
              WHERE storage_root_id = $1 AND presence = 'present' AND last_seen_job IS DISTINCT FROM $2",
        )
        .bind(root.to_string())
        .bind(job.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(id, path)| Ok((id.parse().map_err(|_| corrupt("asset_locations.id", &id))?, path)))
            .collect()
    }

    async fn mark_locations_missing(&self, ids: &[LocationId]) -> AppResult<u64> {
        let now = now();
        let mut tx = super::convert::write_tx(&self.pool).await?;
        let mut changed = 0;
        for id in ids {
            changed += sqlx::query(
                "UPDATE asset_locations SET presence = 'missing', updated_at = $2 WHERE id = $1 AND presence = 'present'",
            )
            .bind(id.to_string())
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?
            .rows_affected();
        }
        tx.commit().await.map_err(db_err)?;
        Ok(changed)
    }

    async fn active_job_for_root(&self, root: StorageRootId) -> AppResult<Option<JobId>> {
        let id: Option<String> = sqlx::query_scalar(
            "SELECT id FROM jobs WHERE storage_root_id = $1 AND status IN ('queued', 'running')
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
            "UPDATE jobs SET status = 'interrupted', finished_at = $1,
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
            "SELECT status, generator, error FROM derivatives WHERE library_id = $1 AND sha256 = $2 AND variant = $3",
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
             VALUES ($1, $2, $3, $4, $5, $6, $7)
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

    async fn snapshot_to(&self, target: &std::path::Path) -> AppResult<imgstow_application::backup::SnapshotSummary> {
        Catalog::snapshot_to(self, target).await
    }

    async fn append_audit(&self, action: &str, subject: &str, details: serde_json::Value) -> AppResult<()> {
        sqlx::query("INSERT INTO audit_events (at, action, subject, details) VALUES ($1, $2, $3, $4)")
            .bind(now())
            .bind(action)
            .bind(subject)
            .bind(details.to_string())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn count_users(&self) -> AppResult<u64> {
        super::accounts::count(&self.pool).await
    }

    async fn create_user(
        &self,
        user: &imgstow_application::accounts::NewUserRecord,
        first: bool,
    ) -> AppResult<imgstow_application::accounts::User> {
        super::accounts::create(&self.pool, user, first).await
    }

    async fn user_record_by_name(&self, key: &str) -> AppResult<Option<imgstow_application::accounts::UserRecord>> {
        super::accounts::by_name(&self.pool, key).await
    }

    async fn user_record(
        &self,
        id: imgstow_domain::UserId,
    ) -> AppResult<Option<imgstow_application::accounts::UserRecord>> {
        super::accounts::by_id(&self.pool, id).await
    }

    async fn list_users(&self) -> AppResult<Vec<imgstow_application::accounts::User>> {
        super::accounts::list(&self.pool).await
    }

    async fn update_user(
        &self,
        id: imgstow_domain::UserId,
        revision: u64,
        update: &imgstow_application::accounts::UserUpdate,
    ) -> AppResult<imgstow_application::accounts::User> {
        super::accounts::update(&self.pool, id, revision, update).await
    }

    async fn set_password(
        &self,
        id: imgstow_domain::UserId,
        password_hash: &str,
        keep: Option<imgstow_domain::SessionId>,
    ) -> AppResult<()> {
        super::accounts::set_password(&self.pool, id, password_hash, keep).await
    }

    async fn create_session(
        &self,
        session: &imgstow_application::accounts::SessionRecord,
        token_hash: &str,
        max_per_user: usize,
    ) -> AppResult<()> {
        super::accounts::create_session(&self.pool, session, token_hash, max_per_user).await
    }

    async fn session_by_token(
        &self,
        token_hash: &str,
    ) -> AppResult<
        Option<(
            imgstow_application::accounts::SessionRecord,
            imgstow_application::accounts::UserRecord,
        )>,
    > {
        super::accounts::session_by_token(&self.pool, token_hash).await
    }

    async fn touch_session(&self, id: imgstow_domain::SessionId, at: OffsetDateTime) -> AppResult<()> {
        super::accounts::touch_session(&self.pool, id, at).await
    }

    async fn delete_session(&self, id: imgstow_domain::SessionId) -> AppResult<()> {
        super::accounts::delete_session(&self.pool, id).await
    }

    async fn delete_sessions_of(
        &self,
        user: imgstow_domain::UserId,
        keep: Option<imgstow_domain::SessionId>,
    ) -> AppResult<u64> {
        super::accounts::delete_sessions_of(&self.pool, user, keep).await
    }

    async fn list_sessions(
        &self,
        user: imgstow_domain::UserId,
    ) -> AppResult<Vec<imgstow_application::accounts::SessionRecord>> {
        super::accounts::list_sessions(&self.pool, user).await
    }

    async fn library_of(&self, resource: imgstow_application::access::Resource) -> AppResult<Option<LibraryId>> {
        super::members::library_of(&self.pool, resource).await
    }

    async fn library_role(
        &self,
        library: LibraryId,
        user: imgstow_domain::UserId,
    ) -> AppResult<Option<imgstow_application::access::LibraryRole>> {
        super::members::role_of(&self.pool, library, user).await
    }

    async fn member_libraries(
        &self,
        user: imgstow_domain::UserId,
    ) -> AppResult<Vec<(LibraryId, imgstow_application::access::LibraryRole)>> {
        super::members::libraries_of(&self.pool, user).await
    }

    async fn library_members(&self, library: LibraryId) -> AppResult<Vec<imgstow_application::access::LibraryMember>> {
        super::members::members(&self.pool, library).await
    }

    async fn set_library_member(
        &self,
        library: LibraryId,
        user: imgstow_domain::UserId,
        role: imgstow_application::access::LibraryRole,
        at: OffsetDateTime,
    ) -> AppResult<()> {
        super::members::set(&self.pool, library, user, role, at).await
    }

    async fn remove_library_member(&self, library: LibraryId, user: imgstow_domain::UserId) -> AppResult<bool> {
        super::members::remove(&self.pool, library, user).await
    }

    async fn personal_marks(
        &self,
        user: imgstow_domain::UserId,
        assets: &[AssetId],
    ) -> AppResult<std::collections::HashMap<AssetId, (u8, bool)>> {
        let mut marks = std::collections::HashMap::new();
        for chunk in assets.chunks(500) {
            let mut query =
                QueryBuilder::<Db>::new("SELECT asset_id, rating, favorite FROM asset_marks WHERE user_id = ");
            query.push_bind(user.to_string()).push(" AND asset_id IN (");
            let mut list = query.separated(", ");
            for id in chunk {
                list.push_bind(id.to_string());
            }
            query.push(")");
            let rows = query.build().fetch_all(&self.pool).await.map_err(db_err)?;
            for row in rows {
                let rating = get_u32(&row, "rating")?.unwrap_or(0).min(u32::from(MAX_RATING)) as u8;
                marks.insert(get_id(&row, "asset_id")?, (rating, get::<bool>(&row, "favorite")?));
            }
        }
        Ok(marks)
    }

    async fn set_personal_marks(
        &self,
        user: imgstow_domain::UserId,
        library: LibraryId,
        assets: &[AssetId],
        rating: Option<u8>,
        favorite: Option<bool>,
        at: OffsetDateTime,
    ) -> AppResult<Vec<AssetId>> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let mut done = Vec::with_capacity(assets.len());
        let at = ts(at);
        for asset in assets {
            // A new row starts from the shared marks, so that setting only
            // the stars keeps the favourite the account saw.
            let changed = sqlx::query(
                "INSERT INTO asset_marks (user_id, asset_id, rating, favorite, updated_at)
                 SELECT $1, a.id, COALESCE($3, a.rating), COALESCE($4, a.favorite), $5
                   FROM assets a WHERE a.id = $2 AND a.library_id = $6
                 ON CONFLICT (user_id, asset_id) DO UPDATE
                    SET rating = COALESCE($3, asset_marks.rating), favorite = COALESCE($4, asset_marks.favorite),
                        updated_at = $5",
            )
            .bind(user.to_string())
            .bind(asset.to_string())
            .bind(rating.map(i64::from))
            .bind(favorite)
            .bind(&at)
            .bind(library.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?
            .rows_affected();
            if changed > 0 {
                done.push(*asset);
            }
        }
        tx.commit().await.map_err(db_err)?;
        Ok(done)
    }

    async fn clear_personal_marks(&self, user: imgstow_domain::UserId, assets: &[AssetId]) -> AppResult<()> {
        for chunk in assets.chunks(500) {
            let mut query = QueryBuilder::<Db>::new("DELETE FROM asset_marks WHERE user_id = ");
            query.push_bind(user.to_string()).push(" AND asset_id IN (");
            let mut list = query.separated(", ");
            for id in chunk {
                list.push_bind(id.to_string());
            }
            query.push(")");
            query.build().execute(&self.pool).await.map_err(db_err)?;
        }
        Ok(())
    }

    async fn insert_share_link(&self, link: &imgstow_application::share::ShareLink, token_hash: &str) -> AppResult<()> {
        super::share::insert(&self.pool, link, token_hash).await
    }

    async fn get_share_link(
        &self,
        id: imgstow_domain::ShareLinkId,
    ) -> AppResult<Option<imgstow_application::share::ShareLink>> {
        super::share::by_id(&self.pool, id).await
    }

    async fn share_link_by_hash(&self, token_hash: &str) -> AppResult<Option<imgstow_application::share::ShareLink>> {
        super::share::by_hash(&self.pool, token_hash).await
    }

    async fn share_links_of_album(&self, album: AlbumId) -> AppResult<Vec<imgstow_application::share::ShareLink>> {
        super::share::of_album(&self.pool, album).await
    }

    async fn share_links_of_library(
        &self,
        library: LibraryId,
    ) -> AppResult<Vec<imgstow_application::share::ShareLink>> {
        super::share::of_library(&self.pool, library).await
    }

    async fn revoke_share_link(&self, id: imgstow_domain::ShareLinkId, at: OffsetDateTime) -> AppResult<()> {
        super::share::revoke(&self.pool, id, at).await
    }

    async fn touch_share_link(&self, id: imgstow_domain::ShareLinkId, at: OffsetDateTime) -> AppResult<()> {
        super::share::touch(&self.pool, id, at).await
    }

    async fn count_assets_in_library(&self, library: LibraryId, assets: &[AssetId]) -> AppResult<u64> {
        let mut total = 0;
        let mut distinct: Vec<String> = assets.iter().map(ToString::to_string).collect();
        distinct.sort_unstable();
        distinct.dedup();
        for chunk in distinct.chunks(500) {
            let mut query = QueryBuilder::<Db>::new("SELECT COUNT(*) FROM assets WHERE library_id = ");
            query.push_bind(library.to_string()).push(" AND id IN (");
            let mut list = query.separated(", ");
            for id in chunk {
                list.push_bind(id.clone());
            }
            query.push(")");
            let n: i64 = query.build_query_scalar().fetch_one(&self.pool).await.map_err(db_err)?;
            total += ucount("assets", n)?;
        }
        Ok(total)
    }

    async fn adopt_libraries(&self, user: imgstow_domain::UserId, at: OffsetDateTime) -> AppResult<u64> {
        super::members::adopt(&self.pool, user, at).await
    }
}

impl Catalog {
    /// Day counts of a whole library from the trigger-maintained
    /// `asset_day_counts` (a few thousand rows instead of every asset).
    async fn library_days(&self, library: LibraryId, filter: &TimelineFilter) -> AppResult<Vec<DayCount>> {
        let mut query = QueryBuilder::<Db>::new(
            "SELECT day, CAST(SUM(count) AS BIGINT) AS n FROM asset_day_counts WHERE library_id = ",
        );
        query.push_bind(library.to_string());
        match filter.kind {
            None => {}
            Some(KindFilter::Photos) => {
                query.push(" AND kind IN ('image', 'raw')");
            }
            Some(KindFilter::Videos) => {
                query.push(" AND kind = 'video'");
            }
        }
        query.push(match filter.order {
            TimelineOrder::Newest => " GROUP BY day HAVING SUM(count) > 0 ORDER BY day DESC",
            TimelineOrder::Oldest | TimelineOrder::Manual => " GROUP BY day HAVING SUM(count) > 0 ORDER BY day ASC",
        });
        let rows = query.build().fetch_all(&self.pool).await.map_err(db_err)?;
        rows.iter()
            .map(|row| {
                Ok(DayCount {
                    day: get(row, "day")?,
                    count: ucount("n", get(row, "n")?)?,
                })
            })
            .collect()
    }
}

/// Keywords as stored in `assets.keywords`: a JSON array, NULL when there are none.
fn keywords_json(keywords: &[String]) -> Option<String> {
    if keywords.is_empty() {
        return None;
    }
    serde_json::to_string(keywords).ok()
}

fn keywords_from_json(value: Option<String>) -> AppResult<Vec<String>> {
    match value {
        None => Ok(Vec::new()),
        Some(text) => serde_json::from_str(&text).map_err(|_| corrupt("keywords", text)),
    }
}

fn sidecar_from_row(row: &DbRow) -> AppResult<Option<SidecarFile>> {
    let Some(raw) = get::<Option<String>>(row, "sidecar_path")? else {
        return Ok(None);
    };
    let path = RelativeMediaPath::new(raw.clone()).map_err(|_| corrupt("sidecar_path", raw))?;
    Ok(Some(SidecarFile {
        path,
        size_bytes: ucount("sidecar_size", get::<Option<i64>>(row, "sidecar_size")?.unwrap_or(0))?,
        modified_at: mtime_from_ns(get(row, "sidecar_modified_ns")?)?,
    }))
}

/// Catalog rating and flag of a new medium: taken from the file's own rating the
/// first time it is cataloged (1 to 5 stars, -1 = rejected), never afterwards.
fn initial_marks(file_rating: Option<i8>) -> (i64, &'static str) {
    match file_rating {
        Some(r @ 1..=5) => (i64::from(r), "none"),
        Some(-1) => (0, "reject"),
        _ => (0, "none"),
    }
}

/// Inserts a new asset with its first location inside a transaction.
pub(crate) async fn insert_asset_rows(
    tx: &mut Conn,
    asset: &NewAsset,
    location: &NewLocation,
    job: JobId,
) -> AppResult<()> {
    if location.asset_id != asset.id {
        return Err(AppError::InvalidInput("location belongs to a different asset".into()));
    }
    let now = now();
    let m = &asset.metadata;
    let d = &m.descriptive;
    let (lat, lon) = gps(m);
    let (rating, flag) = initial_marks(d.rating);
    sqlx::query(
        "INSERT INTO assets
           (id, library_id, kind, format, capture_local, capture_offset, capture_source, capture_sort,
            width, height, orientation, duration_ms, camera_make, camera_model, lens_model,
            gps_latitude, gps_longitude, video_codec, audio_codec, created_at, updated_at,
            title, description, creator, copyright, keywords, file_rating, rating, flag, motion_video_bytes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $20,
                 $21, $22, $23, $24, $25, $26, $27, $28, $29)",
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
    .bind(&d.title)
    .bind(&d.description)
    .bind(&d.creator)
    .bind(&d.copyright)
    .bind(keywords_json(&d.keywords))
    .bind(d.rating.map(i64::from))
    .bind(rating)
    .bind(flag)
    .bind(m.motion_video_bytes.map(count))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    insert_location_row(tx, location, job, &now).await
}

/// Inserts a location of an existing asset (scan, import, transfer).
pub(crate) async fn insert_location_row(tx: &mut Conn, location: &NewLocation, job: JobId, now: &str) -> AppResult<()> {
    let sidecar = location.sidecar.as_ref();
    sqlx::query(
        "INSERT INTO asset_locations
           (id, asset_id, storage_root_id, relative_path, collision_key, size_bytes, modified_at_ns,
            content_sha256, presence, last_seen_job, created_at, updated_at, parent_path, metadata_version,
            sidecar_path, sidecar_size, sidecar_modified_ns)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'present', $9, $10, $10, $11, $12, $13, $14, $15)",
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
    .bind(now)
    .bind(location.relative_path.parent())
    .bind(i64::from(location.metadata_version))
    .bind(sidecar.map(|c| c.path.as_str()))
    .bind(sidecar.map(|c| count(c.size_bytes)))
    .bind(sidecar.and_then(|c| mtime_ns(c.modified_at)))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Another file whose path differs only by letter case or Unicode form.
///
/// `+relative_path`: without the plus SQLite walks the (root, path) index to skip
/// the sort and reads every location of the folder, which made the first scan of
/// 100k files quadratic (5.7 ms per file at 20k). With it the collision index
/// finds the few candidates and sorts them.
pub(super) const COLLIDING_PATH: &str = concat!(
    "SELECT relative_path FROM asset_locations
  WHERE storage_root_id = $1 AND collision_key = $2 AND relative_path <> $3
  ORDER BY ",
    unindexed!(),
    "relative_path LIMIT 1"
);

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
        let n = TimelineOrder::Newest;
        let c = encode_cursor(n, "2023-07-14T16:30:05", &id);
        assert_eq!(decode_cursor(&c, n).unwrap(), ("2023-07-14T16:30:05".to_owned(), id));
        assert!(decode_cursor(&c, TimelineOrder::Oldest).is_err(), "other order");
        assert!(decode_cursor("garbage", n).is_err());
        assert!(decode_cursor("n|2023-07-14T16:30:05|not-a-uuid", n).is_err());
        assert!(decode_cursor("n|x' OR 1=1 --|00000000-0000-0000-0000-000000000000", n).is_err());
    }
}
