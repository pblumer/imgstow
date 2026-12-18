//! Ports implemented by adapters.

use crate::error::AppResult;
use crate::model::*;
use async_trait::async_trait;
use imgstow_domain::{
    AccessMode, AlbumId, AlbumName, AssetId, Availability, JobId, JobStatus, LibraryId, LocationId, MediaFormat,
    RelativeMediaPath, SmartAlbumId, StorageRootId,
};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

/// Relational catalog: the authoritative view of libraries, assets and jobs.
#[async_trait]
pub trait CatalogRepository: Send + Sync {
    async fn create_library(&self, library: &Library) -> AppResult<()>;
    async fn list_libraries(&self) -> AppResult<Vec<Library>>;
    async fn get_library(&self, id: LibraryId) -> AppResult<Option<Library>>;

    async fn insert_storage_root(&self, root: &StorageRoot) -> AppResult<()>;
    async fn list_storage_roots(&self, library: LibraryId) -> AppResult<Vec<StorageRoot>>;
    async fn get_storage_root(&self, id: StorageRootId) -> AppResult<Option<StorageRoot>>;
    async fn set_root_availability(&self, id: StorageRootId, availability: Availability) -> AppResult<()>;
    async fn set_root_scanned(&self, id: StorageRootId, at: OffsetDateTime) -> AppResult<()>;

    async fn find_location(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<KnownLocation>>;
    /// Returns an existing location below the root whose collision key equals
    /// the given path's key but whose exact path differs.
    async fn find_colliding_path(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<String>>;
    /// Inserts a new asset and its first location atomically.
    async fn insert_asset_with_location(&self, asset: &NewAsset, location: &NewLocation, job: JobId) -> AppResult<()>;
    /// Records changed content of an existing location (external modification)
    /// and refreshes the asset's metadata. The asset keeps its identity.
    #[allow(clippy::too_many_arguments)]
    async fn update_location_content(
        &self,
        location: LocationId,
        asset: AssetId,
        format: MediaFormat,
        metadata: &ExtractedMetadata,
        capture: &imgstow_domain::CaptureTime,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
        sha256: &str,
        job: JobId,
        metadata_version: u32,
    ) -> AppResult<()>;
    /// Marks a location as seen by `job` (present again if it was missing) and
    /// records the current size and modification time.
    async fn mark_location_seen(
        &self,
        location: LocationId,
        job: JobId,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
    ) -> AppResult<()>;
    /// Marks present locations below the root that were not seen by `job` as
    /// missing. Only called after a complete scan of a reachable root.
    async fn mark_unseen_missing(&self, root: StorageRootId, job: JobId) -> AppResult<u64>;

    /// Timeline, newest first, optionally restricted to one folder.
    async fn list_assets(
        &self,
        library: LibraryId,
        filter: &TimelineFilter,
        start: &PageStart,
        limit: u32,
    ) -> AppResult<AssetPage>;
    /// Applies `changes` to every asset whose revision still matches, in one
    /// transaction; reports conflicts and unknown assets per item.
    async fn update_assets(
        &self,
        library: LibraryId,
        items: &[AssetVersion],
        changes: &AssetChanges,
    ) -> AppResult<BatchUpdateResult>;
    /// Tags of a library with their asset counts, sorted by path.
    async fn list_tags(&self, library: LibraryId) -> AppResult<Vec<TagCount>>;

    /// Moves media of `library` to the trash at `at`, or restores them when
    /// `at` is `None`. Returns how many changed state.
    async fn set_trashed(&self, library: LibraryId, ids: &[AssetId], at: Option<OffsetDateTime>) -> AppResult<u64>;
    /// Removes trashed media of `library` from the catalog (with their album,
    /// tag and location records) and records their files as excluded from
    /// scans. Media not in the trash are left alone. Files are never touched.
    async fn purge_trashed(&self, library: LibraryId, ids: &[AssetId]) -> AppResult<u64>;
    /// Up to `limit` trashed media of `library`, trashed before `before` if given.
    async fn trashed_assets(
        &self,
        library: LibraryId,
        before: Option<OffsetDateTime>,
        limit: u32,
    ) -> AppResult<Vec<AssetId>>;
    async fn set_trash_retention(&self, library: LibraryId, days: u32) -> AppResult<()>;
    async fn find_exclusion(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<ExcludedFile>>;
    async fn remove_exclusion(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<()>;

    /// Smart albums of a library, sorted by name.
    async fn list_smart_albums(&self, library: LibraryId) -> AppResult<Vec<SmartAlbum>>;
    async fn get_smart_album(&self, id: SmartAlbumId) -> AppResult<Option<SmartAlbum>>;
    /// `Conflict` if another smart album of the library has the same name.
    async fn insert_smart_album(
        &self,
        library: LibraryId,
        name: &AlbumName,
        rule: &SmartRule,
    ) -> AppResult<SmartAlbumId>;
    /// `Conflict` on a stale revision or a taken name.
    async fn update_smart_album(&self, id: SmartAlbumId, update: &SmartAlbumUpdate) -> AppResult<()>;
    async fn delete_smart_album(&self, id: SmartAlbumId, revision: u64) -> AppResult<()>;
    /// Cameras, lenses and formats of a library, most frequent first.
    async fn facets(&self, library: LibraryId, limit: u32) -> AppResult<Facets>;

    /// Albums and album folders of a library, sorted by name.
    async fn list_albums(&self, library: LibraryId) -> AppResult<Vec<Album>>;
    async fn get_album(&self, id: AlbumId) -> AppResult<Option<Album>>;
    /// Creates an album or folder. `Conflict` if a sibling has the same name;
    /// the parent must be a folder of the same library.
    async fn insert_album(
        &self,
        library: LibraryId,
        parent: Option<AlbumId>,
        kind: AlbumKind,
        name: &AlbumName,
    ) -> AppResult<AlbumId>;
    /// Renames and/or moves; `Conflict` if the revision is not current.
    async fn update_album(&self, id: AlbumId, update: &AlbumUpdate) -> AppResult<()>;
    /// Deletes an album (only its assignments, never media) or an empty folder.
    async fn delete_album(&self, id: AlbumId, revision: u64) -> AppResult<()>;
    async fn change_album_items(
        &self,
        library: LibraryId,
        album: AlbumId,
        add: &[AssetId],
        remove: &[AssetId],
    ) -> AppResult<AlbumItemsResult>;
    /// Media per local capture day, in the filter's order.
    async fn timeline_days(&self, library: LibraryId, filter: &TimelineFilter) -> AppResult<Vec<DayCount>>;
    /// Present files per folder of a storage root.
    async fn folder_counts(&self, root: StorageRootId) -> AppResult<Vec<FolderCount>>;
    async fn get_asset(&self, id: AssetId) -> AppResult<Option<AssetDetail>>;
    /// Location suitable for reading the original: present and on a root that
    /// is not known to be offline.
    async fn readable_location(
        &self,
        asset: AssetId,
    ) -> AppResult<Option<(StorageRoot, RelativeMediaPath, String, MediaFormat)>>;

    async fn create_job(&self, job: &Job) -> AppResult<()>;
    async fn update_job_progress(&self, id: JobId, progress: &JobProgress) -> AppResult<()>;
    async fn finish_job(
        &self,
        id: JobId,
        status: JobStatus,
        progress: &JobProgress,
        message: Option<&str>,
    ) -> AppResult<()>;
    /// Records a per-item problem. Warnings do not count as errors.
    async fn add_job_issue(&self, id: JobId, severity: IssueSeverity, item: &str, message: &str) -> AppResult<()>;
    async fn get_job(&self, id: JobId) -> AppResult<Option<Job>>;
    async fn list_job_issues(&self, id: JobId, limit: u32) -> AppResult<Vec<JobItemIssue>>;
    async fn list_jobs(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Job>>;
    async fn active_job_for_root(&self, root: StorageRootId) -> AppResult<Option<JobId>>;
    /// Marks jobs left in `running`/`queued` by a previous process as interrupted.
    async fn mark_stale_jobs_interrupted(&self) -> AppResult<u64>;

    async fn get_derivative(
        &self,
        library: LibraryId,
        sha256: &str,
        variant: &str,
    ) -> AppResult<Option<DerivativeRecord>>;
    async fn put_derivative(
        &self,
        library: LibraryId,
        sha256: &str,
        variant: &str,
        record: &DerivativeRecord,
    ) -> AppResult<()>;

    async fn append_audit(&self, action: &str, subject: &str, details: serde_json::Value) -> AppResult<()>;
}

/// A file discovered while walking a storage root.
#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub path: RelativeMediaPath,
    pub format: MediaFormat,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub enum ScanEvent {
    File(DiscoveredFile),
    /// An entry or folder that could not be read. The walk is incomplete, so
    /// no location below the root may be marked missing afterwards.
    Problem {
        item: String,
        message: String,
    },
    /// An entry that was read but cannot be cataloged (for example a name that
    /// is not valid UTF-8). Reported as a warning; the walk stays complete.
    Skipped {
        item: String,
        message: String,
    },
}

/// Capabilities of a storage provider, versioned with the API.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct StorageCapabilities {
    pub version: u32,
    pub read: bool,
    pub write: bool,
    pub delete: bool,
    pub range_read: bool,
    pub list: bool,
    pub atomic_rename: bool,
    pub local_path_access: bool,
}

/// Access to the content below storage roots.
#[async_trait]
pub trait StorageProvider: Send + Sync {
    fn capabilities(&self, access: AccessMode) -> StorageCapabilities;

    /// Resolves and validates a user-supplied folder location and returns its
    /// canonical form. Fails when the folder does not exist or is unreadable.
    async fn resolve_folder(&self, location: &str) -> AppResult<PathBuf>;

    /// Checks whether the root is currently reachable.
    async fn check_available(&self, root: &StorageRoot) -> AppResult<()>;

    /// Walks the root and sends discovered media files. Blocking work runs on
    /// a blocking thread. Symbolic links are not followed.
    async fn scan(
        &self,
        root: &StorageRoot,
        events: tokio::sync::mpsc::Sender<ScanEvent>,
        cancel: CancellationToken,
    ) -> AppResult<()>;

    /// Computes the SHA-256 of an original (hex, lowercase).
    async fn sha256(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<String>;

    /// Returns a local file path for reading the original by external tools.
    /// Enforces that the result stays inside the root (no symlink escape).
    async fn local_file(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<PathBuf>;
}

/// Reads technical and descriptive metadata from originals.
#[async_trait]
pub trait MetadataReader: Send + Sync {
    async fn read(&self, file: &Path, format: MediaFormat) -> AppResult<ExtractedMetadata>;
}

/// Renders derivatives (thumbnails) from originals into the cache.
#[async_trait]
pub trait ThumbnailRenderer: Send + Sync {
    /// Name and version of the generator, stored with each derivative.
    fn generator(&self) -> String;
    /// Renders a JPEG thumbnail whose longer edge is at most `max_edge` pixels,
    /// with EXIF orientation applied exactly once, to `output`.
    async fn render(&self, file: &Path, format: MediaFormat, max_edge: u32, output: &Path) -> AppResult<()>;
    /// Availability of the external tools this renderer relies on.
    async fn tools(&self) -> Vec<ToolStatus>;
}
