//! Records exchanged between the application layer, its ports and hosts.

use imgstow_domain::{
    AccessMode, AlbumId, AlbumName, AssetId, Availability, CaptureTime, CaptureTimeSource, Flag, JobId, JobStatus,
    LibraryId, LocationId, MediaFormat, MediaKind, Presence, RelativeMediaPath, SmartAlbumId, StorageRootId, TagPath,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub use crate::smart::{
    CameraCount, Facets, FormatCount, LocationRule, OnlineRule, RuleMatch, SmartAlbum, SmartAlbumUpdate, SmartRule,
    ValueCount,
};
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Library {
    pub id: LibraryId,
    pub name: String,
    /// Days media stay in the trash before they are removed from the catalog.
    pub trash_retention_days: u32,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Filesystem,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Filesystem => "filesystem",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "filesystem" => Some(Self::Filesystem),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StorageRoot {
    pub id: StorageRootId,
    pub library_id: LibraryId,
    pub provider: ProviderKind,
    /// Canonical location (absolute folder path for the filesystem provider).
    pub location: String,
    pub display_name: String,
    pub access_mode: AccessMode,
    pub availability: Availability,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_scan_at: Option<OffsetDateTime>,
}

/// Technical metadata extracted from an original.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtractedMetadata {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// EXIF orientation 1..=8 as stored in the original.
    pub orientation: Option<u16>,
    pub capture_time: Option<CaptureTime>,
    pub duration_ms: Option<u64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub gps: Option<(f64, f64)>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    /// Non-fatal problems found while reading metadata.
    pub warnings: Vec<String>,
}

/// A new asset discovered by a scan together with its first location.
#[derive(Debug, Clone)]
pub struct NewAsset {
    pub id: AssetId,
    pub library_id: LibraryId,
    pub kind: MediaKind,
    pub format: MediaFormat,
    pub metadata: ExtractedMetadata,
    pub capture_time: CaptureTime,
}

#[derive(Debug, Clone)]
pub struct NewLocation {
    pub id: LocationId,
    pub asset_id: AssetId,
    pub storage_root_id: StorageRootId,
    pub relative_path: RelativeMediaPath,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
    pub content_sha256: String,
    pub metadata_version: u32,
}

/// The catalog's view of an existing location, used for incremental scans.
#[derive(Debug, Clone)]
pub struct KnownLocation {
    pub id: LocationId,
    pub asset_id: AssetId,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
    pub content_sha256: String,
    pub presence: Presence,
    /// Metadata extraction version that produced the asset's metadata.
    pub metadata_version: u32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AssetSummary {
    pub id: AssetId,
    pub kind: MediaKind,
    pub format: MediaFormat,
    pub file_name: String,
    /// Local wall-clock capture time `YYYY-MM-DDTHH:MM:SS`.
    pub capture_local: String,
    /// UTC offset of the capture time, if known.
    pub capture_offset: Option<String>,
    pub capture_source: CaptureTimeSource,
    /// Display dimensions after applying the EXIF orientation.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    /// Whether at least one location is present on a reachable root.
    pub available: bool,
    /// Stars 0 (unrated) to 5.
    pub rating: u8,
    pub favorite: bool,
    pub flag: Flag,
    /// When the medium was moved to the trash; absent outside the trash.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub trashed_at: Option<OffsetDateTime>,
    /// Optimistic concurrency token; send it back with changes.
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AssetLocationView {
    pub id: LocationId,
    pub storage_root_id: StorageRootId,
    pub root_display_name: String,
    pub relative_path: String,
    pub size_bytes: u64,
    pub content_sha256: String,
    pub presence: Presence,
    pub root_availability: Availability,
    pub access_mode: AccessMode,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AssetDetail {
    #[serde(flatten)]
    pub summary: AssetSummary,
    pub library_id: LibraryId,
    pub orientation: Option<u16>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub locations: Vec<AssetLocationView>,
    /// Tag paths, sorted.
    pub tags: Vec<String>,
    /// Albums containing this medium.
    pub albums: Vec<AlbumId>,
}

/// Restricts a timeline to one folder of a storage root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderFilter {
    pub root: StorageRootId,
    /// Folder relative to the root, `""` for the top level.
    pub path: String,
    /// Include media in subfolders.
    pub recursive: bool,
}

/// Number of present files directly in one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCount {
    pub path: String,
    pub count: u64,
}

/// One folder of a storage root's real directory structure (only folders that
/// contain media, directly or below).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FolderNode {
    /// Path relative to the storage root, `""` for the root itself.
    pub path: String,
    /// Last path component (the root's display name for the root).
    pub name: String,
    /// 0 for the root.
    pub depth: u32,
    /// Media files directly in this folder.
    pub media_count: u64,
    /// Media files in this folder and all subfolders.
    pub total_count: u64,
}

/// Order of a timeline. Both sort by the local (wall-clock) capture time, so
/// that every capture day forms one contiguous group (ADR 0011).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimelineOrder {
    #[default]
    Newest,
    Oldest,
}

/// Restricts a timeline to a kind of media.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum KindFilter {
    /// Images including camera raw files.
    Photos,
    Videos,
}

/// Which media a timeline shows and in which order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineFilter {
    pub folder: Option<FolderFilter>,
    pub kind: Option<KindFilter>,
    pub order: TimelineOrder,
    /// At least this many stars (1 to 5).
    pub min_rating: Option<u8>,
    /// Only favourites.
    pub favorite: bool,
    pub flag: Option<Flag>,
    /// This tag or any tag below it.
    pub tag: Option<TagPath>,
    /// Only media in this album.
    pub album: Option<AlbumId>,
    /// Only media matching this smart album's rule (resolved into `rule`).
    pub smart_album: Option<SmartAlbumId>,
    /// Only media matching this rule (checked by the service).
    pub rule: Option<SmartRule>,
    /// The trash instead of the library: only trashed media (all other views
    /// never show them).
    pub trash: bool,
}

impl TimelineFilter {
    /// True when only folder, kind and order are set (the whole-library day
    /// counts can then be read from the maintained table).
    pub fn is_plain(&self) -> bool {
        self.folder.is_none()
            && self.min_rating.is_none()
            && !self.favorite
            && self.flag.is_none()
            && self.tag.is_none()
            && self.album.is_none()
            && self.smart_album.is_none()
            && self.rule.is_none()
            && !self.trash
    }
}

/// Changes applied to several assets at once. Absent fields stay unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetChanges {
    pub rating: Option<u8>,
    pub favorite: Option<bool>,
    pub flag: Option<Flag>,
    pub add_tags: Vec<TagPath>,
    pub remove_tags: Vec<TagPath>,
}

impl AssetChanges {
    pub fn is_empty(&self) -> bool {
        self.rating.is_none()
            && self.favorite.is_none()
            && self.flag.is_none()
            && self.add_tags.is_empty()
            && self.remove_tags.is_empty()
    }
}

/// An asset and the revision a change is based on (or its new revision).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AssetVersion {
    pub id: AssetId,
    pub revision: u64,
}

/// Outcome of a batch change: every requested asset is in exactly one list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct BatchUpdateResult {
    /// Changed assets with their new revision.
    pub updated: Vec<AssetVersion>,
    /// Assets changed elsewhere since the given revision (current revision);
    /// nothing was applied to them.
    pub conflicts: Vec<AssetVersion>,
    /// Assets not found in this library.
    pub missing: Vec<AssetId>,
}

/// Album folders group albums and folders; albums hold media.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumKind {
    Album,
    Folder,
}

impl AlbumKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Folder => "folder",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "album" => Some(Self::Album),
            "folder" => Some(Self::Folder),
            _ => None,
        }
    }
}

/// An album or album folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Album {
    pub id: AlbumId,
    pub library_id: LibraryId,
    /// Containing album folder; none at the top level.
    pub parent_id: Option<AlbumId>,
    pub kind: AlbumKind,
    pub name: String,
    /// Incremented by every rename or move; sent back with changes (CAT-06).
    pub revision: u64,
    /// Media in an album (0 for folders).
    pub count: u64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// Rename and/or move of an album, based on the revision the client saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumUpdate {
    pub revision: u64,
    pub name: Option<AlbumName>,
    /// `Some(None)` moves to the top level.
    pub parent: Option<Option<AlbumId>>,
}

/// Outcome of adding media to or removing them from an album.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct AlbumItemsResult {
    /// Media newly added (already contained ones are not counted).
    pub added: u64,
    pub removed: u64,
    /// Media that do not exist in this library; nothing was done for them.
    pub missing: Vec<AssetId>,
}

/// Outcome of moving media to the trash, restoring or removing them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct TrashResult {
    /// Media whose state changed (others were already in the requested state,
    /// unknown, or, for removal, not in the trash).
    pub changed: u64,
}

/// A file removed from the catalog that scans leave out while it is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExcludedFile {
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
}

/// A tag with the number of assets carrying it directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TagCount {
    pub path: String,
    pub count: u64,
}

/// Where a page of a timeline starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PageStart {
    #[default]
    Beginning,
    /// `next_cursor` of the previous page (sequential reading).
    Cursor(String),
    /// Random access: skip `offset` items of capture day `day` (`YYYY-MM-DD`)
    /// in the timeline order. Together with the day counts of the timeline
    /// this reaches any position with a single query.
    Day { day: String, offset: u32 },
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AssetPage {
    pub items: Vec<AssetSummary>,
    /// Opaque cursor for the next page; absent on the last page.
    pub next_cursor: Option<String>,
    /// Number of matching media; only on a page from the beginning (otherwise
    /// use the timeline summary, which counting on every page would repeat).
    pub total: Option<u64>,
}

/// Media per local capture day, in the timeline order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DayCount {
    /// `YYYY-MM-DD` (local wall-clock date of the capture).
    pub day: String,
    pub count: u64,
}

/// Shape of a timeline: the days with media and their counts. Clients use it
/// for group headers, the scroll height and random access ([`PageStart::Day`]).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Timeline {
    pub total: u64,
    pub days: Vec<DayCount>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Scan,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scan => "scan",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "scan" => Some(Self::Scan),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Job {
    pub id: JobId,
    pub kind: JobKind,
    pub library_id: LibraryId,
    pub storage_root_id: Option<StorageRootId>,
    pub status: JobStatus,
    /// Files discovered so far.
    pub discovered: u64,
    /// Files processed (cataloged, unchanged or failed).
    pub processed: u64,
    pub added: u64,
    pub updated: u64,
    pub unchanged: u64,
    pub missing: u64,
    pub error_count: u64,
    pub warning_count: u64,
    pub message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub finished_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Default)]
pub struct JobProgress {
    pub discovered: u64,
    pub processed: u64,
    pub added: u64,
    pub updated: u64,
    pub unchanged: u64,
    pub missing: u64,
    pub error_count: u64,
    pub warning_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    Warning,
    Error,
}

impl IssueSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "warning" => Some(Self::Warning),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JobItemIssue {
    pub severity: IssueSeverity,
    pub item: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DerivativeStatus {
    Ready,
    Failed,
}

#[derive(Debug, Clone)]
pub struct DerivativeRecord {
    pub status: DerivativeStatus,
    pub generator: String,
    pub error: Option<String>,
}

/// Availability of an external media tool.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ToolStatus {
    pub name: String,
    pub available: bool,
    pub version: Option<String>,
    pub detail: Option<String>,
}
