//! Roles per library and their enforcement (IAM-01.3, ADR 0055).
//!
//! On a server, an account sees a library only as a member of it, with one
//! of three roles. Each role grants a fixed set of rights; the API checks the
//! right a route needs against the role in the library that the requested
//! resource belongs to, before any handler runs. A library the account is
//! not a member of answers as if it did not exist, so ids of other
//! libraries reveal nothing. The desktop's single user ([`Actor::Local`])
//! has every right.

use imgstow_domain::{
    AlbumId, AssetId, EditVariantId, ExportId, ImportId, JobId, LibraryId, SmartAlbumId, StorageRootId, TransferId,
    UploadId, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::accounts::{Actor, username_key};
use crate::error::{AppError, AppResult};
use crate::model::Library;
use crate::service::App;

/// The role of an account in one library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LibraryRole {
    /// Sees and downloads.
    Viewer,
    /// Also imports, organises, edits and moves media to the trash.
    Editor,
    /// Also configures storage, deletes for good and manages members.
    Admin,
}

impl LibraryRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Admin => "admin",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "viewer" => Some(Self::Viewer),
            "editor" => Some(Self::Editor),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }

    /// Whether the role grants `permission` (IAM-01.3).
    pub fn allows(self, permission: Permission) -> bool {
        match permission {
            Permission::View | Permission::Download => true,
            Permission::Import | Permission::Create | Permission::Change | Permission::Delete => self >= Self::Editor,
            Permission::Share | Permission::Purge | Permission::Storage | Permission::Manage => self == Self::Admin,
        }
    }
}

/// A right within a library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// See media, metadata, albums, jobs and previews.
    View,
    /// Take copies out: exports of metadata, photos and videos.
    Download,
    /// Bring media in.
    Import,
    /// Create albums, smart albums and edit variants.
    Create,
    /// Change marks, tags, albums and edits; run and stop jobs.
    Change,
    /// Move media to the trash and take them out again.
    Delete,
    /// Share with others (members, links).
    Share,
    /// Delete for good: purge, empty the trash.
    Purge,
    /// Configure storage: folders, buckets, managed storage, transfers,
    /// offline copies, scan rules, integrity checks.
    Storage,
    /// Rename the library, change its settings and members.
    Manage,
}

/// Something that belongs to exactly one library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Library(LibraryId),
    Asset(AssetId),
    Album(AlbumId),
    SmartAlbum(SmartAlbumId),
    Job(JobId),
    Import(ImportId),
    Export(ExportId),
    Transfer(TransferId),
    Upload(UploadId),
    Root(StorageRootId),
    Variant(EditVariantId),
    ShareLink(imgstow_domain::ShareLinkId),
}

/// A member of a library, as members see the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LibraryMember {
    pub user_id: UserId,
    pub username: String,
    pub display_name: String,
    pub role: LibraryRole,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub added_at: OffsetDateTime,
}

/// Adds an account to a library or changes its role.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct MemberRequest {
    /// The user name of the account.
    pub username: String,
    pub role: LibraryRole,
}

fn not_found() -> AppError {
    // The same answer whether the thing does not exist or is not visible.
    AppError::NotFound("not found or not visible to this account".into())
}

impl App {
    /// The library a resource belongs to.
    pub async fn library_of(&self, resource: Resource) -> AppResult<LibraryId> {
        let library = match resource {
            Resource::Library(id) => self.inner.catalog.get_library(id).await?.map(|l| l.id),
            Resource::Upload(id) => match self.get_upload(id).await {
                Ok(upload) => Some(upload.library_id),
                Err(AppError::NotFound(_)) => None,
                Err(err) => return Err(err),
            },
            other => self.inner.catalog.library_of(other).await?,
        };
        library.ok_or_else(not_found)
    }

    /// The role of the actor in a library: every right for the desktop's
    /// user, the membership for an account (`None`: not a member).
    pub async fn library_role(&self, actor: Actor, library: LibraryId) -> AppResult<Option<LibraryRole>> {
        match actor {
            Actor::Local => Ok(Some(LibraryRole::Admin)),
            Actor::User { id, .. } => self.inner.catalog.library_role(library, id).await,
        }
    }

    /// Checks that the actor has `permission` in the library of `resource`.
    /// Not a member (or no such thing): not found. A member without the
    /// right: forbidden.
    pub async fn authorize(&self, actor: Actor, resource: Resource, permission: Permission) -> AppResult<LibraryId> {
        let library = self.library_of(resource).await?;
        match self.library_role(actor, library).await? {
            None => Err(not_found()),
            Some(role) if role.allows(permission) => Ok(library),
            Some(role) => Err(AppError::Forbidden(format!(
                "the role {} in this library does not allow this",
                role.as_str()
            ))),
        }
    }

    /// The libraries the actor sees, each with the actor's role (accounts).
    pub async fn libraries_for(&self, actor: Actor) -> AppResult<Vec<Library>> {
        let libraries = self.inner.catalog.list_libraries().await?;
        let Actor::User { id, .. } = actor else {
            return Ok(libraries);
        };
        let roles = self.inner.catalog.member_libraries(id).await?;
        Ok(libraries
            .into_iter()
            .filter_map(|mut library| {
                let role = roles.iter().find(|(l, _)| *l == library.id).map(|(_, r)| *r)?;
                library.role = Some(role);
                Some(library)
            })
            .collect())
    }

    /// Creates a library; an account becomes its administrator.
    pub async fn create_library_as(&self, actor: Actor, name: &str) -> AppResult<Library> {
        let mut library = self.create_library(name).await?;
        if let Actor::User { id, .. } = actor {
            self.inner
                .catalog
                .set_library_member(library.id, id, LibraryRole::Admin, OffsetDateTime::now_utc())
                .await?;
            library.role = Some(LibraryRole::Admin);
        }
        Ok(library)
    }

    /// The members of a library (members see them).
    pub async fn library_members(&self, actor: Actor, library: LibraryId) -> AppResult<Vec<LibraryMember>> {
        self.authorize(actor, Resource::Library(library), Permission::View)
            .await?;
        self.inner.catalog.library_members(library).await
    }

    /// Adds an account to a library, or changes its role (library
    /// administrators). One administrator always remains.
    pub async fn set_library_member(
        &self,
        actor: Actor,
        library: LibraryId,
        request: MemberRequest,
    ) -> AppResult<LibraryMember> {
        self.authorize(actor, Resource::Library(library), Permission::Manage)
            .await?;
        let user = self
            .inner
            .catalog
            .user_record_by_name(&username_key(&request.username))
            .await?
            .filter(|u| !u.user.disabled)
            .ok_or_else(|| AppError::NotFound("no enabled account has this user name".into()))?
            .user;
        self.inner
            .catalog
            .set_library_member(library, user.id, request.role, OffsetDateTime::now_utc())
            .await?;
        self.inner
            .catalog
            .append_audit(
                "library.member",
                &library.to_string(),
                json!({ "user": user.id.to_string(), "role": request.role.as_str(), "by": actor_label(actor) }),
            )
            .await?;
        self.publish_library(library);
        self.inner
            .catalog
            .library_members(library)
            .await?
            .into_iter()
            .find(|m| m.user_id == user.id)
            .ok_or_else(|| AppError::Internal("member not stored".into()))
    }

    /// Removes an account from a library (library administrators, or the
    /// account itself leaving). One administrator always remains.
    pub async fn remove_library_member(&self, actor: Actor, library: LibraryId, user: UserId) -> AppResult<()> {
        let leaving = matches!(actor, Actor::User { id, .. } if id == user);
        let permission = if leaving { Permission::View } else { Permission::Manage };
        self.authorize(actor, Resource::Library(library), permission).await?;
        if !self.inner.catalog.remove_library_member(library, user).await? {
            return Err(not_found());
        }
        self.inner
            .catalog
            .append_audit(
                "library.member_removed",
                &library.to_string(),
                json!({ "user": user.to_string(), "by": actor_label(actor) }),
            )
            .await?;
        self.publish_library(library);
        Ok(())
    }
}

impl App {
    /// Fails unless every one of `assets` and `albums` belongs to `library`:
    /// ids of other libraries in a request are refused, not left out.
    pub(crate) async fn require_own(
        &self,
        library: LibraryId,
        assets: &[AssetId],
        albums: &[AlbumId],
    ) -> AppResult<()> {
        let mut distinct = assets.to_vec();
        distinct.sort_unstable();
        distinct.dedup();
        if self.inner.catalog.count_assets_in_library(library, &distinct).await? != distinct.len() as u64 {
            return Err(AppError::NotFound("some of the media are not in this library".into()));
        }
        for album in albums {
            if self.inner.catalog.library_of(Resource::Album(*album)).await? != Some(library) {
                return Err(AppError::NotFound("some of the albums are not in this library".into()));
            }
        }
        Ok(())
    }
}

fn actor_label(actor: Actor) -> String {
    match actor {
        Actor::Local => "local".into(),
        Actor::User { id, .. } => id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_grant_their_rights_and_no_more() {
        use LibraryRole::*;
        use Permission::*;
        let all = [
            View, Download, Import, Create, Change, Delete, Share, Purge, Storage, Manage,
        ];
        let granted = |role: LibraryRole| all.iter().filter(|p| role.allows(**p)).count();
        assert_eq!((granted(Viewer), granted(Editor), granted(Admin)), (2, 6, 10));
        assert!(Viewer.allows(Download) && !Viewer.allows(Change));
        assert!(Editor.allows(Delete) && !Editor.allows(Purge) && !Editor.allows(Storage));
        for role in [Viewer, Editor, Admin] {
            assert_eq!(LibraryRole::parse(role.as_str()), Some(role));
        }
    }
}
