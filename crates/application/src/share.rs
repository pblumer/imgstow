//! Share links (IAM-01.4, ADR 0057): read-only links to one album for people
//! without an account. A link carries a random token that the catalog keeps
//! only as SHA-256; it ends at its expiry or when revoked. What a link shows
//! is deliberately little: the album's media (not in the trash) as pictures
//! without metadata, their kind, size and capture day, and their position only
//! when the link says so. Originals never leave through a link.

use crate::App;
use crate::accounts::{Actor, new_token, token_hash};
use crate::error::{AppError, AppResult};
use crate::model::{AlbumKind, AssetSummary, PageStart, TimelineFilter, TimelineOrder};
use imgstow_domain::{AlbumId, AssetId, LibraryId, MediaKind, ShareLinkId, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;

/// Longest validity of a link.
pub const MAX_SHARE_DAYS: u16 = 365;
/// Links per album, revoked and expired ones included until they are removed.
pub const MAX_LINKS_PER_ALBUM: usize = 20;
/// Media per page of a shared album.
pub const MAX_SHARED_PAGE: u32 = 200;
/// How often the last use of a link is recorded at most.
const TOUCH_INTERVAL: Duration = Duration::minutes(5);

/// A share link as its library's administrators see it (never its token).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ShareLink {
    pub id: ShareLinkId,
    pub album_id: AlbumId,
    pub library_id: LibraryId,
    /// The account that made it; absent for the desktop or a removed account.
    pub created_by: Option<UserId>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub revoked_at: Option<OffsetDateTime>,
    /// Visitors may save pictures (rendered, without metadata).
    pub allow_download: bool,
    /// Visitors see where media were taken.
    pub show_location: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_used_at: Option<OffsetDateTime>,
}

impl ShareLink {
    /// Whether the link still opens its album at `now`.
    pub fn is_active(&self, now: OffsetDateTime) -> bool {
        self.revoked_at.is_none() && now < self.expires_at
    }
}

/// What a new link allows.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewShareLink {
    /// Days until the link ends, 1 to 365.
    pub expires_in_days: u16,
    #[serde(default)]
    pub allow_download: bool,
    #[serde(default)]
    pub show_location: bool,
}

/// A new link with its token, shown only this once.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CreatedShareLink {
    #[serde(flatten)]
    pub link: ShareLink,
    /// Put it into the address as `/#share=<token>`; it is not kept.
    pub token: String,
}

/// The shared album as a visitor sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SharedAlbum {
    pub name: String,
    pub count: u64,
    pub allow_download: bool,
    pub show_location: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: OffsetDateTime,
}

/// One medium of a shared album, without file names or camera data.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SharedItem {
    pub id: AssetId,
    pub kind: MediaKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    /// Local capture day `YYYY-MM-DD`.
    pub capture_day: String,
    /// Changes with the shown edit; add it to picture URLs as `e`.
    pub edit: Option<String>,
    /// Only when the link shows locations.
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SharedPage {
    pub items: Vec<SharedItem>,
    pub next_cursor: Option<String>,
}

/// A link that opens its album now.
#[derive(Debug, Clone)]
pub struct OpenShare {
    pub link: ShareLink,
}

impl App {
    /// Makes a link to `album` (an album, not an album folder).
    pub async fn create_share_link(
        &self,
        actor: Actor,
        album: AlbumId,
        request: NewShareLink,
    ) -> AppResult<CreatedShareLink> {
        if request.expires_in_days == 0 || request.expires_in_days > MAX_SHARE_DAYS {
            return Err(AppError::InvalidInput(format!(
                "a link lasts 1 to {MAX_SHARE_DAYS} days"
            )));
        }
        let album = self
            .inner
            .catalog
            .get_album(album)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("album {album}")))?;
        if album.kind != AlbumKind::Album {
            return Err(AppError::InvalidInput(
                "only albums can be shared, not album folders".into(),
            ));
        }
        if self.inner.catalog.share_links_of_album(album.id).await?.len() >= MAX_LINKS_PER_ALBUM {
            return Err(AppError::Conflict(format!(
                "an album has at most {MAX_LINKS_PER_ALBUM} links; remove old ones first"
            )));
        }
        let now = OffsetDateTime::now_utc();
        let link = ShareLink {
            id: ShareLinkId::new(),
            album_id: album.id,
            library_id: album.library_id,
            created_by: actor.user().ok(),
            created_at: now,
            expires_at: now + Duration::days(i64::from(request.expires_in_days)),
            revoked_at: None,
            allow_download: request.allow_download,
            show_location: request.show_location,
            last_used_at: None,
        };
        let token = new_token();
        self.inner.catalog.insert_share_link(&link, &token_hash(&token)).await?;
        self.inner
            .catalog
            .append_audit(
                "share.create",
                &album.library_id.to_string(),
                json!({
                    "link": link.id.to_string(),
                    "album": album.id.to_string(),
                    "days": request.expires_in_days,
                    "allow_download": link.allow_download,
                    "show_location": link.show_location,
                }),
            )
            .await?;
        Ok(CreatedShareLink { link, token })
    }

    pub async fn album_share_links(&self, album: AlbumId) -> AppResult<Vec<ShareLink>> {
        self.inner.catalog.share_links_of_album(album).await
    }

    pub async fn library_share_links(&self, library: LibraryId) -> AppResult<Vec<ShareLink>> {
        self.require_library(library).await?;
        self.inner.catalog.share_links_of_library(library).await
    }

    /// Ends a link at once; visitors who opened it are refused from their
    /// next request on. Revoking twice is no error.
    pub async fn revoke_share_link(&self, id: ShareLinkId) -> AppResult<ShareLink> {
        let link = self
            .inner
            .catalog
            .get_share_link(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("share link {id}")))?;
        if link.revoked_at.is_some() {
            return Ok(link);
        }
        self.inner
            .catalog
            .revoke_share_link(id, OffsetDateTime::now_utc())
            .await?;
        self.inner
            .catalog
            .append_audit(
                "share.revoke",
                &link.library_id.to_string(),
                json!({ "link": id.to_string(), "album": link.album_id.to_string() }),
            )
            .await?;
        self.inner
            .catalog
            .get_share_link(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("share link {id}")))
    }

    /// The link of `token` if it opens its album now. Unknown, expired and
    /// revoked links give the same answer.
    pub async fn open_share(&self, token: &str) -> AppResult<OpenShare> {
        let refused = || AppError::NotFound("this link is not valid (any more)".into());
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(refused());
        }
        let link = self
            .inner
            .catalog
            .share_link_by_hash(&token_hash(token))
            .await?
            .ok_or_else(refused)?;
        let now = OffsetDateTime::now_utc();
        if !link.is_active(now) {
            return Err(refused());
        }
        if link.last_used_at.is_none_or(|t| now - t >= TOUCH_INTERVAL) {
            self.inner.catalog.touch_share_link(link.id, now).await?;
        }
        Ok(OpenShare { link })
    }

    pub async fn shared_album(&self, share: &OpenShare) -> AppResult<SharedAlbum> {
        let album = self
            .inner
            .catalog
            .get_album(share.link.album_id)
            .await?
            .ok_or_else(|| AppError::NotFound("this link is not valid (any more)".into()))?;
        Ok(SharedAlbum {
            name: album.name,
            count: album.count,
            allow_download: share.link.allow_download,
            show_location: share.link.show_location,
            expires_at: share.link.expires_at,
        })
    }

    pub async fn shared_items(&self, share: &OpenShare, start: PageStart, limit: u32) -> AppResult<SharedPage> {
        let filter = TimelineFilter {
            album: Some(share.link.album_id),
            order: TimelineOrder::Manual,
            ..TimelineFilter::default()
        };
        let page = self
            .list_assets(share.link.library_id, filter, start, limit.clamp(1, MAX_SHARED_PAGE))
            .await?;
        let mut items = Vec::with_capacity(page.items.len());
        for item in page.items {
            items.push(self.shared_item(share, item).await?);
        }
        Ok(SharedPage {
            items,
            next_cursor: page.next_cursor,
        })
    }

    async fn shared_item(&self, share: &OpenShare, item: AssetSummary) -> AppResult<SharedItem> {
        let (gps_latitude, gps_longitude) = if share.link.show_location {
            let detail = self.get_asset(item.id).await?;
            (detail.gps_latitude, detail.gps_longitude)
        } else {
            (None, None)
        };
        Ok(SharedItem {
            id: item.id,
            kind: item.kind,
            width: item.width,
            height: item.height,
            duration_ms: item.duration_ms,
            capture_day: item.capture_local.chars().take(10).collect(),
            edit: item.edit,
            gps_latitude,
            gps_longitude,
        })
    }

    /// Fails unless `asset` is in the shared album and not in the trash.
    async fn require_shared(&self, share: &OpenShare, asset: AssetId) -> AppResult<()> {
        let missing = || AppError::NotFound(format!("asset {asset}"));
        let detail = self.get_asset(asset).await.map_err(|_| missing())?;
        if detail.library_id != share.link.library_id
            || detail.summary.trashed_at.is_some()
            || !detail.albums.contains(&share.link.album_id)
        {
            return Err(missing());
        }
        Ok(())
    }

    /// Thumbnail or preview (rendered without metadata) of a shared medium.
    pub async fn shared_picture(&self, share: &OpenShare, asset: AssetId, preview: bool) -> AppResult<PathBuf> {
        self.require_shared(share, asset).await?;
        if preview {
            self.preview(asset, false).await
        } else {
            self.thumbnail(asset, false).await
        }
    }

    /// A shared medium's preview for saving, if the link allows downloads.
    pub async fn shared_download(&self, share: &OpenShare, asset: AssetId) -> AppResult<PathBuf> {
        if !share.link.allow_download {
            return Err(AppError::Forbidden("this link does not allow saving pictures".into()));
        }
        self.shared_picture(share, asset, true).await
    }

    /// The converted preview of a shared video (no metadata), converted on
    /// first request.
    pub async fn shared_video_preview(
        &self,
        share: &OpenShare,
        asset: AssetId,
        start: bool,
    ) -> AppResult<crate::video_preview::VideoPreviewState> {
        self.require_shared(share, asset).await?;
        if start {
            self.start_video_preview(asset, false).await
        } else {
            self.video_preview(asset).await
        }
    }

    pub async fn shared_video_file(
        &self,
        share: &OpenShare,
        asset: AssetId,
    ) -> AppResult<crate::thumbnails::PlayableVideo> {
        self.require_shared(share, asset).await?;
        self.video_preview_file(asset).await
    }
}
