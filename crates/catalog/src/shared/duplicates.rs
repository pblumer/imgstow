//! Bit-identical duplicates (LIB-03.5): media of a library whose files have the
//! same SHA-256. Nothing is removed here except by an explicit decision, which
//! moves media to the trash (catalog only; files stay untouched).

use super::Pool;
use super::convert::*;
use imgstow_application::model::{DuplicateKey, DuplicateSummary};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AssetId, LibraryId};
use time::OffsetDateTime;

/// Content hashes that occur more than once in the whole catalog (answered from
/// the hash index alone), narrowed to media of the library outside the trash.
/// Columns: `sha`, `size`, `ids` (comma separated), `ignored`.
macro_rules! groups_cte {
    () => {
        concat!("WITH candidates AS (
             SELECT content_sha256 AS sha FROM asset_locations
              GROUP BY content_sha256 HAVING COUNT(*) > 1
         ),
         groups AS (
             SELECT c.sha AS sha, MAX(l.size_bytes) AS size,
                    ", distinct_ids!(), " AS ids, COUNT(DISTINCT a.id) AS n,
                    EXISTS (SELECT 1 FROM duplicate_ignores d WHERE d.library_id = $1 AND d.sha256 = c.sha) AS ignored
               FROM candidates c
               JOIN asset_locations l ON l.content_sha256 = c.sha
               JOIN assets a ON a.id = l.asset_id
              WHERE a.library_id = $1 AND a.trashed_at IS NULL
              GROUP BY c.sha
             HAVING COUNT(DISTINCT a.id) > 1
         )")
    };
}

pub async fn summary(pool: &Pool, library: LibraryId) -> AppResult<DuplicateSummary> {
    let (groups, extra, bytes, ignored): (i64, i64, i64, i64) = sqlx::query_as(concat!(
        groups_cte!(),
        " SELECT COALESCE(SUM(CASE WHEN ignored THEN 0 ELSE 1 END), 0),
                 CAST(COALESCE(SUM(CASE WHEN ignored THEN 0 ELSE n - 1 END), 0) AS BIGINT),
                 CAST(COALESCE(SUM(CASE WHEN ignored THEN 0 ELSE (n - 1) * size END), 0) AS BIGINT),
                 COALESCE(SUM(CASE WHEN ignored THEN 1 ELSE 0 END), 0)
            FROM groups"
    ))
    .bind(library.to_string())
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    Ok(DuplicateSummary {
        groups: ucount("groups", groups)?,
        extra: ucount("extra", extra)?,
        extra_bytes: ucount("extra_bytes", bytes)?,
        ignored: ucount("ignored", ignored)?,
    })
}

pub async fn groups(
    pool: &Pool,
    library: LibraryId,
    after: Option<(u64, String)>,
    limit: u32,
    ignored: bool,
) -> AppResult<Vec<DuplicateKey>> {
    let (size, sha) = match after {
        Some((size, sha)) => (Some(count(size)), sha),
        None => (None, String::new()),
    };
    let rows: Vec<(String, i64, String, bool)> = sqlx::query_as(concat!(
        groups_cte!(),
        " SELECT sha, size, ids, ignored FROM groups
           WHERE ignored = $2 AND ($3 IS NULL OR size < $3 OR (size = $3 AND sha > $4))
           ORDER BY size DESC, sha LIMIT $5"
    ))
    .bind(library.to_string())
    .bind(ignored)
    .bind(size)
    .bind(sha)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter()
        .map(|(sha256, size, ids, ignored)| {
            let mut assets = ids
                .split(',')
                .map(|id| id.parse().map_err(|_| corrupt("assets.id", id)))
                .collect::<AppResult<Vec<AssetId>>>()?;
            assets.sort();
            Ok(DuplicateKey {
                sha256,
                size_bytes: ucount("size_bytes", size)?,
                assets,
                ignored,
            })
        })
        .collect()
}

pub async fn set_ignored(pool: &Pool, library: LibraryId, sha256: &str, ignored: bool) -> AppResult<()> {
    let library = library.to_string();
    let result = if ignored {
        sqlx::query(
            "INSERT INTO duplicate_ignores (library_id, sha256, created_at) VALUES ($1, $2, $3)
             ON CONFLICT (library_id, sha256) DO NOTHING",
        )
        .bind(library)
        .bind(sha256)
        .bind(now())
        .execute(pool)
        .await
    } else {
        sqlx::query("DELETE FROM duplicate_ignores WHERE library_id = $1 AND sha256 = $2")
            .bind(library)
            .bind(sha256)
            .execute(pool)
            .await
    };
    result.map_err(db_err)?;
    Ok(())
}

pub async fn resolve(
    pool: &Pool,
    library: LibraryId,
    sha256: &str,
    keep: AssetId,
    trash: &[AssetId],
    merge: bool,
    at: OffsetDateTime,
) -> AppResult<u64> {
    let library = library.to_string();
    let keep = keep.to_string();
    let now = now();
    let mut tx = super::convert::write_tx(pool).await?;
    let members: Vec<String> = std::iter::once(keep.clone())
        .chain(trash.iter().map(ToString::to_string))
        .collect();
    for id in &members {
        let member: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM assets a JOIN asset_locations l ON l.asset_id = a.id
                             WHERE a.id = $1 AND a.library_id = $2 AND a.trashed_at IS NULL
                               AND l.content_sha256 = $3)",
        )
        .bind(id)
        .bind(&library)
        .bind(sha256)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        if !member {
            return Err(AppError::Conflict(
                "the group changed meanwhile; reload it and decide again".into(),
            ));
        }
    }
    for other in trash {
        let other = other.to_string();
        if merge {
            sqlx::query(concat!(
                "UPDATE assets
                    SET rating = ",
                greatest!(),
                "(rating, (SELECT rating FROM assets WHERE id = $2)),
                        favorite = ",
                greatest!(),
                "(favorite, (SELECT favorite FROM assets WHERE id = $2))
                  WHERE id = $1",
            ))
            .bind(&keep)
            .bind(&other)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            sqlx::query(
                "INSERT INTO asset_tags (asset_id, tag_id) SELECT $1, tag_id FROM asset_tags WHERE asset_id = $2
                 ON CONFLICT (asset_id, tag_id) DO NOTHING",
            )
            .bind(&keep)
            .bind(&other)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            sqlx::query(
                "INSERT INTO album_items (album_id, asset_id, added_at)
                 SELECT album_id, $1, $3 FROM album_items WHERE asset_id = $2
                 ON CONFLICT (album_id, asset_id) DO NOTHING",
            )
            .bind(&keep)
            .bind(&other)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        sqlx::query(
            "UPDATE assets SET trashed_at = $2, revision = revision + 1, updated_at = $3
              WHERE id = $1 AND trashed_at IS NULL",
        )
        .bind(&other)
        .bind(ts(at))
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    if merge {
        sqlx::query("UPDATE assets SET revision = revision + 1, updated_at = $2 WHERE id = $1")
            .bind(&keep)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(trash.len() as u64)
}
