//! Bit-identical duplicates (LIB-03.5, ADR 0017). Media whose files have the
//! same SHA-256 are grouped with everything needed to compare them
//! (resolution, capture time, locations, organisation). Nothing is removed
//! automatically: the user keeps one medium per group and moves the others to
//! the trash (catalog only, restorable), or marks the group as intended.

use crate::error::{AppError, AppResult};
use crate::model::{
    AssetDetail, DuplicateDecision, DuplicateGroup, DuplicatePage, DuplicateResolution, DuplicateSummary,
};
use crate::service::{App, MAX_BATCH_ITEMS};
use imgstow_domain::{AssetId, LibraryId};
use serde_json::json;
use std::collections::HashSet;
use time::OffsetDateTime;

/// Groups per page.
pub const DEFAULT_DUPLICATE_PAGE: u32 = 20;
pub const MAX_DUPLICATE_PAGE: u32 = 100;
/// Media shown per group (larger groups are rare; the rest stay untouched).
const MAX_GROUP_MEDIA: usize = 50;
/// Decisions per request.
const MAX_DECISIONS: usize = 100;

impl App {
    pub async fn duplicate_summary(&self, library: LibraryId) -> AppResult<DuplicateSummary> {
        self.require_library(library).await?;
        self.inner.catalog.duplicate_summary(library).await
    }

    /// Groups of media with the same content, largest files first.
    pub async fn duplicate_groups(
        &self,
        library: LibraryId,
        cursor: Option<&str>,
        limit: Option<u32>,
        ignored: bool,
    ) -> AppResult<DuplicatePage> {
        self.require_library(library).await?;
        let limit = limit.unwrap_or(DEFAULT_DUPLICATE_PAGE).clamp(1, MAX_DUPLICATE_PAGE);
        let after = cursor.map(decode_cursor).transpose()?;
        let mut keys = self
            .inner
            .catalog
            .duplicate_groups(library, after, limit + 1, ignored)
            .await?;
        let more = keys.len() > limit as usize;
        keys.truncate(limit as usize);
        let next_cursor = more
            .then(|| keys.last().map(|k| encode_cursor(k.size_bytes, &k.sha256)))
            .flatten();
        let mut groups = Vec::with_capacity(keys.len());
        for key in keys {
            let mut assets = Vec::with_capacity(key.assets.len().min(MAX_GROUP_MEDIA));
            for id in key.assets.into_iter().take(MAX_GROUP_MEDIA) {
                if let Some(detail) = self.inner.catalog.get_asset(id).await? {
                    assets.push(detail);
                }
            }
            let Some(suggested) = suggest(&assets) else { continue };
            groups.push(DuplicateGroup {
                sha256: key.sha256,
                size_bytes: key.size_bytes,
                ignored: key.ignored,
                suggested,
                assets,
            });
        }
        Ok(DuplicatePage { groups, next_cursor })
    }

    /// Marks a group as intended (it no longer counts as a duplicate), or undoes that.
    pub async fn set_duplicate_ignored(&self, library: LibraryId, sha256: &str, ignored: bool) -> AppResult<()> {
        self.require_library(library).await?;
        check_sha(sha256)?;
        self.inner.catalog.set_duplicate_ignored(library, sha256, ignored).await
    }

    /// Applies the user's decisions: per group, one medium is kept and the
    /// chosen others move to the trash. With `merge`, the kept medium takes
    /// over the highest rating, the favourite mark, tags and albums of the
    /// others first, so no organisation is lost. A group that changed since it
    /// was shown is left as it is and reported as stale.
    pub async fn resolve_duplicates(
        &self,
        library: LibraryId,
        decisions: Vec<DuplicateDecision>,
        merge: bool,
    ) -> AppResult<DuplicateResolution> {
        self.require_library(library).await?;
        if decisions.is_empty() || decisions.len() > MAX_DECISIONS {
            return Err(AppError::InvalidInput(format!(
                "a request decides 1 to {MAX_DECISIONS} groups"
            )));
        }
        let mut seen = HashSet::new();
        let mut total = 0;
        for d in &decisions {
            check_sha(&d.sha256)?;
            if d.trash.is_empty() || d.trash.contains(&d.keep) {
                return Err(AppError::InvalidInput(
                    "keep one medium and move at least one other to the trash".into(),
                ));
            }
            if !std::iter::once(&d.keep).chain(&d.trash).all(|id| seen.insert(*id)) {
                return Err(AppError::InvalidInput("each medium may appear only once".into()));
            }
            total += d.trash.len() + 1;
        }
        if total > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "a request changes at most {MAX_BATCH_ITEMS} media"
            )));
        }
        let at = OffsetDateTime::now_utc();
        let mut result = DuplicateResolution::default();
        let mut changed = Vec::new();
        for d in decisions {
            match self
                .inner
                .catalog
                .resolve_duplicates(library, &d.sha256, d.keep, &d.trash, merge, at)
                .await
            {
                Ok(trashed) => {
                    result.resolved += 1;
                    result.trashed += trashed;
                    changed.push(d.keep);
                    changed.extend(d.trash);
                }
                Err(AppError::Conflict(_)) => result.stale.push(d.sha256),
                Err(e) => return Err(e),
            }
        }
        if result.resolved > 0 {
            self.inner
                .catalog
                .append_audit(
                    "duplicates.resolve",
                    &library.to_string(),
                    json!({ "groups": result.resolved, "trashed": result.trashed, "merge": merge }),
                )
                .await?;
            self.publish_assets(library, changed);
            self.publish_albums(library);
        }
        Ok(result)
    }
}

/// The medium suggested to keep: one that is available, then the one with
/// the most organisation (rating, favourite, tags, albums), then one in a
/// managed folder, then the one cataloged first (ids are time-ordered; the
/// first one found is most likely the original). Only a suggestion: the user
/// decides.
fn suggest(assets: &[AssetDetail]) -> Option<AssetId> {
    assets
        .iter()
        .max_by(|a, b| score(a).cmp(&score(b)).then_with(|| b.summary.id.cmp(&a.summary.id)))
        .map(|a| a.summary.id)
}

fn score(a: &AssetDetail) -> (bool, usize, bool) {
    let organised = usize::from(a.summary.rating) + usize::from(a.summary.favorite) + a.tags.len() + a.albums.len();
    let managed = a
        .locations
        .iter()
        .any(|l| l.access_mode == imgstow_domain::AccessMode::ReadWrite);
    (a.summary.available, organised, managed)
}

pub(crate) fn check_sha(sha256: &str) -> AppResult<()> {
    if sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(())
    } else {
        Err(AppError::InvalidInput("not a SHA-256 in lower-case hex".into()))
    }
}

fn encode_cursor(size: u64, sha256: &str) -> String {
    format!("{size}.{sha256}")
}

fn decode_cursor(cursor: &str) -> AppResult<(u64, String)> {
    let invalid = || AppError::InvalidInput("invalid cursor".into());
    let (size, sha) = cursor.split_once('.').ok_or_else(invalid)?;
    check_sha(sha).map_err(|_| invalid())?;
    Ok((size.parse().map_err(|_| invalid())?, sha.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_round_trip_and_reject_garbage() {
        let sha = "a".repeat(64);
        assert_eq!(decode_cursor(&encode_cursor(42, &sha)).unwrap(), (42, sha));
        for bad in ["", "42", "x.aaaa", &format!("1.{}", "A".repeat(64))] {
            assert!(decode_cursor(bad).is_err(), "{bad}");
        }
    }
}
