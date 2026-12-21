//! Personal marks (IAM-01.4, ADR 0056): on a server every account keeps its
//! own stars and favourite per medium. Where it has none, it sees the
//! library's shared marks; only those go into XMP sidecars and exports.

use crate::App;
use crate::access::{Permission, Resource};
use crate::accounts::Actor;
use crate::error::{AppError, AppResult};
use crate::model::{AssetChanges, AssetSummary, AssetVersion, BatchUpdateResult, TimelineFilter};
use crate::service::check_changes;
use imgstow_domain::LibraryId;
use std::collections::HashSet;
use time::OffsetDateTime;

impl App {
    /// The filter as `actor` sees it: its own stars and favourites count.
    pub fn filter_for(&self, actor: Actor, mut filter: TimelineFilter) -> TimelineFilter {
        filter.marks_of = actor.user().ok();
        filter
    }

    /// Shows `actor`'s own stars and favourite on the media it marked.
    pub async fn with_personal_marks(&self, actor: Actor, items: &mut [AssetSummary]) -> AppResult<()> {
        let Ok(user) = actor.user() else {
            return Ok(());
        };
        if items.is_empty() {
            return Ok(());
        }
        let ids: Vec<_> = items.iter().map(|i| i.id).collect();
        let marks = self.inner.catalog.personal_marks(user, &ids).await?;
        for item in items {
            if let Some(&(rating, favorite)) = marks.get(&item.id) {
                item.rating = rating;
                item.favorite = favorite;
            }
        }
        Ok(())
    }

    /// A batch change by `actor`. Stars and favourite always become the
    /// account's own; an account that may change the library also sets the
    /// shared marks (and with them the sidecars), flags and tags. Viewers may
    /// set only their own stars and favourites.
    pub async fn update_assets_as(
        &self,
        actor: Actor,
        library: LibraryId,
        items: Vec<AssetVersion>,
        changes: AssetChanges,
    ) -> AppResult<BatchUpdateResult> {
        let Ok(user) = actor.user() else {
            return self.update_assets(library, items, changes).await;
        };
        let personal = changes.rating.is_some() || changes.favorite.is_some();
        let may_change = match self
            .authorize(actor, Resource::Library(library), Permission::Change)
            .await
        {
            Ok(_) => true,
            Err(AppError::Forbidden(_)) => false,
            Err(err) => return Err(err),
        };
        if may_change {
            let result = self.update_assets(library, items, changes.clone()).await?;
            if personal && !result.updated.is_empty() {
                let ids: Vec<_> = result.updated.iter().map(|v| v.id).collect();
                self.inner
                    .catalog
                    .set_personal_marks(
                        user,
                        library,
                        &ids,
                        changes.rating,
                        changes.favorite,
                        OffsetDateTime::now_utc(),
                    )
                    .await?;
            }
            return Ok(result);
        }

        check_changes(&items, &changes)?;
        if changes.flag.is_some() || !changes.add_tags.is_empty() || !changes.remove_tags.is_empty() {
            return Err(AppError::Forbidden(
                "this role sets only its own stars and favourites".into(),
            ));
        }
        let ids: Vec<_> = items.iter().map(|i| i.id).collect();
        let done: HashSet<_> = self
            .inner
            .catalog
            .set_personal_marks(
                user,
                library,
                &ids,
                changes.rating,
                changes.favorite,
                OffsetDateTime::now_utc(),
            )
            .await?
            .into_iter()
            .collect();
        // The shared medium is unchanged, so its revision stays. Nothing is
        // published: others' views do not change, and the own marks are
        // nobody else's business (not even in the audit log).
        let mut result = BatchUpdateResult::default();
        for item in items {
            if done.contains(&item.id) {
                result.updated.push(item);
            } else {
                result.missing.push(item.id);
            }
        }
        Ok(result)
    }
}
