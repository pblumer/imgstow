//! Similar photos (LIB-03.5, ADR 0039).
//!
//! In the background, every photo content gets a dHash computed from the
//! original, shrunk on load. Groups are formed on request: photos whose hashes are at most a
//! few bits apart. Similarity is no proof of identity and nothing happens on
//! its own: the user compares and moves what is not wanted to the trash, or
//! marks a group as checked.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use imgstow_domain::{AssetId, LibraryId};
use tokio::task::JoinSet;

use crate::duplicates::check_sha;
use crate::model::{SimilarGroup, SimilarLevel, SimilarPage, SimilarSummary};
use crate::service::App;
use crate::similar_index;
use crate::{AppError, AppResult};

/// Media handled per catalog query.
const BATCH: u32 = 500;
/// Photos hashed at the same time (each also waits for a render slot).
const PARALLEL: usize = 4;
const DEFAULT_PAGE: u32 = 20;
const MAX_PAGE: u32 = 50;
/// Media shown per group.
const MAX_GROUP_MEDIA: usize = 50;
/// Contents marked as checked per request.
const MAX_CONTENTS: usize = 1000;

impl SimilarLevel {
    /// Bits two dHashes may differ in to count as similar.
    pub fn threshold(self) -> u32 {
        match self {
            Self::Close => 6,
            Self::Loose => 11,
        }
    }
}

/// What a hashing run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SimilarHashReport {
    pub hashed: u64,
    /// Contents that cannot be compared (remembered, not tried again).
    pub failed: u64,
    /// Contents left for a later run (for example, folder offline, tool missing).
    pub skipped: u64,
}

/// Groups of a library at one level, as of a generation.
pub(crate) type CachedClusters = (u64, Arc<Vec<Cluster>>);

/// A group before its media are loaded.
#[derive(Clone)]
pub(crate) struct Cluster {
    key: String,
    contents: Vec<String>,
    /// Media, newest first, with their capture sort key.
    assets: Vec<(AssetId, String)>,
    ignored: bool,
}

impl App {
    /// Asks for hashing in the background; requests while it runs are folded
    /// into one more run.
    pub(crate) fn request_similar_hashing(&self) {
        self.inner.similar_wanted.store(true, Ordering::SeqCst);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let app = self.clone();
        handle.spawn(async move {
            loop {
                let Ok(guard) = app.inner.similar_lock.try_lock() else {
                    return; // the running pass sees the request
                };
                while app.inner.similar_wanted.swap(false, Ordering::SeqCst) {
                    if let Err(err) = app.hash_photos_locked().await {
                        tracing::warn!(error = %err, "comparing photos failed");
                    }
                }
                drop(guard);
                if !app.inner.similar_wanted.load(Ordering::SeqCst) {
                    return;
                }
            }
        });
    }

    /// Hashes every photo content that has no hash yet, now.
    pub async fn hash_similar_photos(&self) -> AppResult<SimilarHashReport> {
        let _guard = self.inner.similar_lock.lock().await;
        self.hash_photos_locked().await
    }

    async fn hash_photos_locked(&self) -> AppResult<SimilarHashReport> {
        let mut report = SimilarHashReport::default();
        let generator = self.inner.renderer.generator();
        // Contents tried in this run (skipped ones come back from the query).
        let mut tried: HashSet<(LibraryId, String)> = HashSet::new();
        let mut from = String::new();
        loop {
            let batch = self.inner.catalog.unhashed_photos(&from, BATCH).await?;
            let Some(last) = batch.last().map(|p| p.sha256.clone()) else {
                break;
            };
            let mut tasks = JoinSet::new();
            let mut progressed = false;
            for item in batch {
                if !tried.insert((item.library, item.sha256.clone())) {
                    continue;
                }
                progressed = true;
                if tasks.len() >= PARALLEL
                    && let Some(done) = tasks.join_next().await
                {
                    self.record_hash(done, &generator, &mut report).await?;
                }
                let app = self.clone();
                tasks.spawn(async move {
                    let result = app.photo_hash(item.asset).await;
                    (item.library, item.sha256, result)
                });
            }
            while let Some(done) = tasks.join_next().await {
                self.record_hash(done, &generator, &mut report).await?;
            }
            self.inner.similar_generation.fetch_add(1, Ordering::SeqCst);
            // Hashed contents drop out of the query; when only skipped ones
            // came back, move past them (hex digests: `last0` follows `last`).
            from = if progressed { last } else { format!("{last}0") };
        }
        if report.hashed > 0 || report.failed > 0 {
            tracing::info!(
                hashed = report.hashed,
                failed = report.failed,
                skipped = report.skipped,
                "photos compared"
            );
        }
        Ok(report)
    }

    async fn record_hash(
        &self,
        done: Result<(LibraryId, String, AppResult<u64>), tokio::task::JoinError>,
        generator: &str,
        report: &mut SimilarHashReport,
    ) -> AppResult<()> {
        let (library, sha256, result) = done.map_err(AppError::internal)?;
        match result {
            Ok(hash) => {
                self.inner
                    .catalog
                    .put_perceptual_hash(library, &sha256, Ok(hash), generator)
                    .await?;
                report.hashed += 1;
            }
            // Content that cannot be read is remembered; other failures
            // (folder offline, tool missing) are tried again next time.
            Err(AppError::Unsupported(reason)) => {
                self.inner
                    .catalog
                    .put_perceptual_hash(library, &sha256, Err(&reason), generator)
                    .await?;
                report.failed += 1;
            }
            Err(err) => {
                tracing::debug!(%sha256, error = %err, "photo not compared yet");
                report.skipped += 1;
            }
        }
        Ok(())
    }

    /// dHash of a photo, upright and unedited, from the original (shrunk on
    /// load). Hashing the thumbnail instead would add one more JPEG round,
    /// which moves hashes of flat areas by several bits. Takes a render slot
    /// like a thumbnail, so the background work never crowds out the grid.
    async fn photo_hash(&self, asset: AssetId) -> AppResult<u64> {
        let (root, relative, _, format) = self
            .inner
            .catalog
            .readable_location(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this photo".into()))?;
        let file = self.inner.storage.local_file(&root, &relative).await?;
        let scratch = self
            .inner
            .config
            .cache_dir
            .join(root.library_id.to_string())
            .join("similar");
        let _permit = self
            .inner
            .thumbnail_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(AppError::internal)?;
        self.inner.renderer.perceptual_hash(&file, format, &scratch).await
    }

    /// Groups of similar photos, newest first, after `cursor`.
    pub async fn similar_groups(
        &self,
        library: LibraryId,
        level: SimilarLevel,
        cursor: Option<&str>,
        limit: Option<u32>,
        ignored: bool,
    ) -> AppResult<SimilarPage> {
        self.require_library(library).await?;
        let limit = limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE) as usize;
        let after = cursor.map(decode_cursor).transpose()?;
        let clusters = self.similar_clusters(library, level).await?;
        let mut page = clusters
            .iter()
            .filter(|c| c.ignored == ignored)
            .filter(|c| {
                after.as_ref().is_none_or(|(newest, key)| {
                    let own = &c.assets[0].1;
                    own < newest || (own == newest && &c.key > key)
                })
            })
            .take(limit + 1)
            .collect::<Vec<_>>();
        let more = page.len() > limit;
        page.truncate(limit);
        let next_cursor = more
            .then(|| page.last().map(|c| encode_cursor(&c.assets[0].1, &c.key)))
            .flatten();
        let mut groups = Vec::with_capacity(page.len());
        for cluster in page {
            let cluster = cluster.clone();
            let mut assets = Vec::new();
            for (id, _) in cluster.assets.iter().take(MAX_GROUP_MEDIA) {
                if let Some(detail) = self.inner.catalog.get_asset(*id).await? {
                    assets.push(detail);
                }
            }
            groups.push(SimilarGroup {
                key: cluster.key,
                contents: cluster.contents,
                ignored: cluster.ignored,
                total: cluster.assets.len() as u64,
                assets,
            });
        }
        Ok(SimilarPage { groups, next_cursor })
    }

    pub async fn similar_summary(&self, library: LibraryId, level: SimilarLevel) -> AppResult<SimilarSummary> {
        self.require_library(library).await?;
        let clusters = self.similar_clusters(library, level).await?;
        let progress = self.inner.catalog.similar_progress(library).await?;
        let open = clusters.iter().filter(|c| !c.ignored);
        Ok(SimilarSummary {
            groups: open.clone().count() as u64,
            media: open.map(|c| c.assets.len() as u64).sum(),
            ignored: clusters.iter().filter(|c| c.ignored).count() as u64,
            progress,
        })
    }

    /// Marks the contents of a group as checked (the group no longer counts),
    /// or undoes that. A content that joins the group later shows it again.
    pub async fn set_similar_ignored(&self, library: LibraryId, contents: Vec<String>, ignored: bool) -> AppResult<()> {
        self.require_library(library).await?;
        if contents.is_empty() || contents.len() > MAX_CONTENTS {
            return Err(AppError::InvalidInput(format!(
                "a request marks 1 to {MAX_CONTENTS} contents"
            )));
        }
        for sha in &contents {
            check_sha(sha)?;
        }
        self.inner
            .catalog
            .set_similar_ignored(library, &contents, ignored)
            .await?;
        self.inner.similar_generation.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    /// The groups, from the cache while nothing changed since they were made.
    async fn similar_clusters(&self, library: LibraryId, level: SimilarLevel) -> AppResult<Arc<Vec<Cluster>>> {
        let generation = self.inner.similar_generation.load(Ordering::SeqCst);
        if let Ok(cache) = self.inner.similar_cache.lock()
            && let Some((made, clusters)) = cache.get(&(library, level))
            && *made == generation
        {
            return Ok(clusters.clone());
        }
        let clusters = Arc::new(self.compute_clusters(library, level).await?);
        if let Ok(mut cache) = self.inner.similar_cache.lock() {
            cache.insert((library, level), (generation, clusters.clone()));
        }
        Ok(clusters)
    }

    async fn compute_clusters(&self, library: LibraryId, level: SimilarLevel) -> AppResult<Vec<Cluster>> {
        let candidates = self.inner.catalog.similar_candidates(library).await?;
        let checked = self.inner.catalog.similar_ignored(library).await?;
        let threshold = level.threshold();
        let hashes: Vec<u64> = candidates.iter().map(|c| c.dhash).collect();
        let groups = tokio::task::spawn_blocking(move || similar_index::cluster(&hashes, threshold))
            .await
            .map_err(AppError::internal)?;
        let mut clusters: Vec<Cluster> = groups
            .into_iter()
            .filter_map(|members| {
                let mut contents = Vec::with_capacity(members.len());
                let mut assets = Vec::new();
                for i in members {
                    let candidate = &candidates[i];
                    if candidate.assets.is_empty() {
                        continue; // only in the trash
                    }
                    contents.push(candidate.sha256.clone());
                    assets.extend(candidate.assets.iter().cloned());
                }
                // Copies of one content are identical duplicates (ADR 0017), not similar photos.
                if contents.len() < 2 {
                    return None;
                }
                contents.sort();
                assets.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                assets.dedup_by(|a, b| a.0 == b.0);
                let ignored = contents.iter().all(|c| checked.contains(c));
                Some(Cluster {
                    key: contents[0].clone(),
                    contents,
                    assets,
                    ignored,
                })
            })
            .collect();
        clusters.sort_by(|a, b| b.assets[0].1.cmp(&a.assets[0].1).then_with(|| a.key.cmp(&b.key)));
        Ok(clusters)
    }
}

fn encode_cursor(newest: &str, key: &str) -> String {
    format!("{newest}|{key}")
}

fn decode_cursor(cursor: &str) -> AppResult<(String, String)> {
    let invalid = || AppError::InvalidInput("invalid cursor".into());
    let (newest, key) = cursor.rsplit_once('|').ok_or_else(invalid)?;
    check_sha(key).map_err(|_| invalid())?;
    if newest.is_empty() || newest.len() > 64 {
        return Err(invalid());
    }
    Ok((newest.to_owned(), key.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_round_trip_and_reject_garbage() {
        let key = "b".repeat(64);
        let cursor = encode_cursor("2024-05-01T10:00:00Z", &key);
        assert_eq!(decode_cursor(&cursor).unwrap(), ("2024-05-01T10:00:00Z".into(), key));
        for bad in ["", "x", "|", &format!("|{}", "b".repeat(64)), "2024|abc"] {
            assert!(decode_cursor(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn levels_stay_within_the_index_limits() {
        for level in [SimilarLevel::Close, SimilarLevel::Loose] {
            assert!(level.threshold() <= similar_index::MAX_THRESHOLD);
        }
    }
}
