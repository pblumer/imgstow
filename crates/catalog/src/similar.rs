//! Similar photos (LIB-03.5, ADR 0039): perceptual hashes per content and the
//! contents the user marked as checked. Grouping happens in the application.

use crate::convert::*;
use imgstow_application::AppResult;
use imgstow_application::model::{SimilarCandidate, SimilarProgress, UnhashedPhoto};
use imgstow_domain::{AssetId, LibraryId};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};

pub async fn unhashed(pool: &SqlitePool, from: &str, limit: u32) -> AppResult<Vec<UnhashedPhoto>> {
    // Walks the content index in order; no grouping, so no sort of the rest.
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT l.content_sha256, a.library_id, a.id
           FROM asset_locations l
           JOIN assets a ON a.id = l.asset_id
          WHERE l.content_sha256 >= ?1 AND a.kind != 'video' AND l.presence = 'present'
            AND NOT EXISTS (SELECT 1 FROM perceptual_hashes p
                             WHERE p.library_id = a.library_id AND p.sha256 = l.content_sha256)
          ORDER BY l.content_sha256
          LIMIT ?2",
    )
    .bind(from)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter()
        .map(|(sha256, library, asset)| {
            Ok(UnhashedPhoto {
                library: library.parse().map_err(|_| corrupt("assets.library_id", &library))?,
                asset: asset.parse().map_err(|_| corrupt("assets.id", &asset))?,
                sha256,
            })
        })
        .collect()
}

pub async fn put(
    pool: &SqlitePool,
    library: LibraryId,
    sha256: &str,
    result: Result<u64, &str>,
    generator: &str,
) -> AppResult<()> {
    let (dhash, error) = match result {
        // The 64 bits are stored as they are in a signed integer.
        Ok(hash) => (Some(hash as i64), None),
        Err(reason) => (None, Some(reason)),
    };
    sqlx::query(
        "INSERT INTO perceptual_hashes (library_id, sha256, dhash, error, generator, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (library_id, sha256) DO UPDATE
            SET dhash = excluded.dhash, error = excluded.error,
                generator = excluded.generator, updated_at = excluded.updated_at",
    )
    .bind(library.to_string())
    .bind(sha256)
    .bind(dhash)
    .bind(error)
    .bind(generator)
    .bind(now())
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn candidates(pool: &SqlitePool, library: LibraryId) -> AppResult<Vec<SimilarCandidate>> {
    let rows: Vec<(String, i64, String, String)> = sqlx::query_as(
        "SELECT p.sha256, p.dhash, a.id, a.capture_sort
           FROM perceptual_hashes p
           JOIN asset_locations l ON l.content_sha256 = p.sha256
           JOIN assets a ON a.id = l.asset_id
          WHERE p.library_id = ?1 AND p.dhash IS NOT NULL
            AND a.library_id = ?1 AND a.kind != 'video' AND a.trashed_at IS NULL",
    )
    .bind(library.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut by_content: HashMap<String, SimilarCandidate> = HashMap::new();
    for (sha256, dhash, id, capture) in rows {
        let id: AssetId = id.parse().map_err(|_| corrupt("assets.id", &id))?;
        let entry = by_content.entry(sha256.clone()).or_insert_with(|| SimilarCandidate {
            sha256,
            dhash: dhash as u64,
            assets: Vec::new(),
        });
        if !entry.assets.iter().any(|(a, _)| *a == id) {
            entry.assets.push((id, capture));
        }
    }
    let mut out: Vec<SimilarCandidate> = by_content.into_values().collect();
    out.sort_unstable_by(|a, b| a.sha256.cmp(&b.sha256));
    Ok(out)
}

pub async fn progress(pool: &SqlitePool, library: LibraryId) -> AppResult<SimilarProgress> {
    let (hashed, failed, pending): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM perceptual_hashes WHERE library_id = ?1 AND dhash IS NOT NULL),
                (SELECT COUNT(*) FROM perceptual_hashes WHERE library_id = ?1 AND dhash IS NULL),
                (SELECT COUNT(DISTINCT l.content_sha256)
                   FROM assets a JOIN asset_locations l ON l.asset_id = a.id
                  WHERE a.library_id = ?1 AND a.kind != 'video' AND l.presence = 'present'
                    AND NOT EXISTS (SELECT 1 FROM perceptual_hashes p
                                     WHERE p.library_id = ?1 AND p.sha256 = l.content_sha256))",
    )
    .bind(library.to_string())
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    Ok(SimilarProgress {
        hashed: ucount("hashed", hashed)?,
        pending: ucount("pending", pending)?,
        failed: ucount("failed", failed)?,
    })
}

pub async fn ignored(pool: &SqlitePool, library: LibraryId) -> AppResult<HashSet<String>> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT sha256 FROM similar_ignores WHERE library_id = ?1")
        .bind(library.to_string())
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(|(s,)| s).collect())
}

pub async fn set_ignored(pool: &SqlitePool, library: LibraryId, contents: &[String], ignored: bool) -> AppResult<()> {
    let library = library.to_string();
    let mut tx = write_tx(pool).await?;
    let at = now();
    for sha in contents {
        let query = if ignored {
            sqlx::query(
                "INSERT INTO similar_ignores (library_id, sha256, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (library_id, sha256) DO NOTHING",
            )
            .bind(&library)
            .bind(sha)
            .bind(&at)
        } else {
            sqlx::query("DELETE FROM similar_ignores WHERE library_id = ?1 AND sha256 = ?2")
                .bind(&library)
                .bind(sha)
        };
        query.execute(&mut *tx).await.map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}
