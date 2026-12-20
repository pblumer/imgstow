//! Live Photo pairs (MED-01.3, ADR 0045): a photo (JPEG or HEIF) and a short
//! video with the same name in the same folder are one medium. The video keeps
//! its own asset and file and points to its photo; listings leave it out.

use crate::convert::*;
use imgstow_application::AppResult;
use imgstow_domain::LibraryId;
use sqlx::SqlitePool;
use std::collections::{BTreeMap, HashMap};

/// Longest video taken as the motion of a Live Photo (they last about 3 s).
pub const LIVE_VIDEO_MAX_MS: i64 = 6_000;

/// `folder/name` of a collision key without its extension, if it has one.
fn stem(key: &str) -> Option<&str> {
    let (stem, ext) = key.rsplit_once('.')?;
    (!ext.is_empty() && !ext.contains('/') && !stem.is_empty() && !stem.ends_with('/')).then_some(stem)
}

/// Finds the pairs of a library again and stores them; returns how many there
/// are. A video pairs only when exactly one photo in its folder has its name
/// (case and Unicode form ignored) and no other video claims that photo.
pub async fn pair_live_photos(pool: &SqlitePool, library: LibraryId) -> AppResult<u64> {
    let library = library.to_string();
    let mut tx = write_tx(pool).await?;
    let videos: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT a.id, l.storage_root_id, l.collision_key
           FROM assets a JOIN asset_locations l ON l.asset_id = a.id AND l.presence = 'present'
          WHERE a.library_id = ?1 AND a.kind = 'video' AND a.duration_ms <= ?2
          ORDER BY a.id, l.id",
    )
    .bind(&library)
    .bind(LIVE_VIDEO_MAX_MS)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_err)?;
    // Photo -> the videos that name it; video -> its photo.
    let mut claims: HashMap<String, Vec<String>> = HashMap::new();
    let mut chosen: BTreeMap<String, String> = BTreeMap::new();
    for (video, root, key) in videos {
        if chosen.contains_key(&video) {
            continue;
        }
        let Some(stem) = stem(&key) else { continue };
        // Every key `stem.<ext>` lies between `stem.` and `stem/` ('/' follows '.').
        let photos: Vec<(String, String)> = sqlx::query_as(
            "SELECT DISTINCT a.id, l.collision_key
               FROM asset_locations l JOIN assets a ON a.id = l.asset_id
              WHERE l.storage_root_id = ?1 AND l.collision_key >= ?2 AND l.collision_key < ?3
                AND l.presence = 'present' AND a.library_id = ?4 AND a.kind = 'image'
                AND a.format IN ('jpeg', 'heif')",
        )
        .bind(&root)
        .bind(format!("{stem}."))
        .bind(format!("{stem}/"))
        .bind(&library)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let mut ids: Vec<String> = photos
            .into_iter()
            .filter(|(_, k)| crate::pairs::stem(k) == Some(stem))
            .map(|(id, _)| id)
            .collect();
        ids.dedup();
        if let [photo] = ids.as_slice() {
            claims.entry(photo.clone()).or_default().push(video.clone());
            chosen.insert(video, photo.clone());
        }
    }
    chosen.retain(|_, photo| claims.get(photo).is_some_and(|v| v.len() == 1));
    sqlx::query("UPDATE assets SET paired_photo_id = NULL WHERE library_id = ?1 AND paired_photo_id IS NOT NULL")
        .bind(&library)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    for (video, photo) in &chosen {
        sqlx::query("UPDATE assets SET paired_photo_id = ?2 WHERE id = ?1")
            .bind(video)
            .bind(photo)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(chosen.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::stem;

    #[test]
    fn stems_drop_only_the_extension() {
        assert_eq!(stem("2024/img_0042.heic"), Some("2024/img_0042"));
        assert_eq!(stem("img_0042.mov"), Some("img_0042"));
        assert_eq!(stem("a.b/noext"), None);
        assert_eq!(stem("folder/.hidden"), None);
        assert_eq!(stem("trailing."), None);
    }
}
