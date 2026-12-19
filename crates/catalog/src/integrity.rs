//! Integrity report (OPS-01.3, ADR 0029): the cataloged files of a root and the
//! findings of an integrity check.

use crate::convert::*;
use imgstow_application::AppResult;
use imgstow_application::model::{CatalogedFile, FindingCount, FindingKind, IntegrityFinding};
use imgstow_domain::{JobId, LibraryId, LocationId, Presence, RelativeMediaPath, StorageRootId};
use sqlx::SqlitePool;

/// asset, location, path, size, mtime, sha256, presence
type FileRow = (String, String, String, i64, Option<i64>, String, String);

/// Cataloged files of a root in path order, after `after`.
pub async fn root_files(
    pool: &SqlitePool,
    root: StorageRootId,
    after: Option<&str>,
    limit: u32,
) -> AppResult<Vec<CatalogedFile>> {
    let rows: Vec<FileRow> = sqlx::query_as(
        "SELECT asset_id, id, relative_path, size_bytes, modified_at_ns, content_sha256, presence
           FROM asset_locations
          WHERE storage_root_id = ?1 AND (?2 IS NULL OR relative_path > ?2)
          ORDER BY relative_path LIMIT ?3",
    )
    .bind(root.to_string())
    .bind(after)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter()
        .map(|(asset, location, path, size, mtime, sha, presence)| {
            Ok(CatalogedFile {
                asset_id: asset.parse().map_err(|_| corrupt("asset_id", &asset))?,
                location_id: location.parse::<LocationId>().map_err(|_| corrupt("id", &location))?,
                relative_path: RelativeMediaPath::new(&path).map_err(|_| corrupt("relative_path", &path))?,
                size_bytes: ucount("size_bytes", size)?,
                modified_at: mtime_from_ns(mtime)?,
                content_sha256: sha,
                presence: Presence::parse(&presence).ok_or_else(|| corrupt("presence", &presence))?,
            })
        })
        .collect()
}

/// Another present copy with this content in the library: folder name and path.
pub async fn other_copy(
    pool: &SqlitePool,
    library: LibraryId,
    sha256: &str,
    except: LocationId,
) -> AppResult<Option<(String, String)>> {
    sqlx::query_as(
        "SELECT r.display_name, l.relative_path
           FROM asset_locations l
           JOIN storage_roots r ON r.id = l.storage_root_id
          WHERE r.library_id = ?1 AND l.content_sha256 = ?2 AND l.id <> ?3 AND l.presence = 'present'
          ORDER BY r.created_at, l.relative_path LIMIT 1",
    )
    .bind(library.to_string())
    .bind(sha256)
    .bind(except.to_string())
    .fetch_optional(pool)
    .await
    .map_err(db_err)
}

pub async fn insert_findings(pool: &SqlitePool, job: JobId, findings: &[IntegrityFinding]) -> AppResult<()> {
    let now = now();
    let mut tx = crate::convert::write_tx(pool).await?;
    for f in findings {
        sqlx::query(
            "INSERT INTO integrity_findings
               (job_id, kind, storage_root_id, relative_path, asset_id, detail, suggestion, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(job.to_string())
        .bind(f.kind.as_str())
        .bind(f.storage_root_id.map(|r| r.to_string()))
        .bind(&f.relative_path)
        .bind(f.asset_id.map(|a| a.to_string()))
        .bind(&f.detail)
        .bind(&f.suggestion)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// kind, root, path, asset, detail, suggestion
type FindingRow = (String, Option<String>, Option<String>, Option<String>, String, String);

pub async fn findings(
    pool: &SqlitePool,
    job: JobId,
    kind: Option<FindingKind>,
    limit: u32,
) -> AppResult<Vec<IntegrityFinding>> {
    let rows: Vec<FindingRow> = sqlx::query_as(
        "SELECT kind, storage_root_id, relative_path, asset_id, detail, suggestion
           FROM integrity_findings
          WHERE job_id = ?1 AND (?2 IS NULL OR kind = ?2)
          ORDER BY id LIMIT ?3",
    )
    .bind(job.to_string())
    .bind(kind.map(FindingKind::as_str))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter()
        .map(|(kind, root, path, asset, detail, suggestion)| {
            Ok(IntegrityFinding {
                kind: FindingKind::parse(&kind).ok_or_else(|| corrupt("kind", &kind))?,
                storage_root_id: root
                    .map(|r| r.parse().map_err(|_| corrupt("storage_root_id", &r)))
                    .transpose()?,
                relative_path: path,
                asset_id: asset
                    .map(|a| a.parse().map_err(|_| corrupt("asset_id", &a)))
                    .transpose()?,
                detail,
                suggestion,
            })
        })
        .collect()
}

pub async fn finding_counts(pool: &SqlitePool, job: JobId) -> AppResult<Vec<FindingCount>> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT kind, COUNT(*) FROM integrity_findings WHERE job_id = ?1 GROUP BY kind ORDER BY kind")
            .bind(job.to_string())
            .fetch_all(pool)
            .await
            .map_err(db_err)?;
    rows.into_iter()
        .map(|(kind, count)| {
            Ok(FindingCount {
                kind: FindingKind::parse(&kind).ok_or_else(|| corrupt("kind", &kind))?,
                count: ucount("count", count)?,
            })
        })
        .collect()
}

/// SQLite's quick check: `["ok"]` when the database is sound.
pub async fn quick_check(pool: &SqlitePool) -> AppResult<Vec<String>> {
    sqlx::query_scalar("PRAGMA quick_check")
        .fetch_all(pool)
        .await
        .map_err(db_err)
}
