//! Records exchanged between the application layer, its ports and hosts.

use imgstow_domain::{
    AccessMode, AlbumId, AlbumName, AssetId, Availability, CaptureTime, CaptureTimeSource, ExportId, Flag, ImportId,
    JobId, JobStatus, LibraryId, LocationId, MediaFormat, MediaKind, Presence, RelativeMediaPath, SearchTerms,
    SmartAlbumId, StorageRootId, TagPath,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub use crate::smart::{
    CameraCount, Facets, FormatCount, ImportSourceCount, LocationRule, OnlineRule, RuleMatch, SmartAlbum,
    SmartAlbumUpdate, SmartRule, ValueCount,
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
    /// The role of the signed-in account (server); absent on the desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::access::LibraryRole>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Filesystem,
    /// S3 or an S3-compatible object store (STO-02, ADR 0047).
    S3,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Filesystem => "filesystem",
            Self::S3 => "s3",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "filesystem" => Some(Self::Filesystem),
            "s3" => Some(Self::S3),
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
    /// Which files a scan catalogs (ADR 0024); empty: every media file.
    #[serde(default)]
    pub scan_filter: imgstow_domain::ScanFilter,
    /// Minutes between automatic rescans (ADR 0026); `None`: manual only.
    #[serde(default)]
    pub auto_scan_minutes: Option<u32>,
    /// Where an S3 root lives; `None` for folders. Never holds a secret.
    #[serde(default)]
    pub connection: Option<crate::s3::S3Connection>,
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
    /// Length of the video appended to a Motion Photo (ADR 0045).
    pub motion_video_bytes: Option<u64>,
    /// Title, description, creator, keywords and rating from XMP and IPTC.
    pub descriptive: DescriptiveMetadata,
    /// Non-fatal problems found while reading metadata.
    pub warnings: Vec<String>,
}

/// Descriptive metadata written by other programs into the file (XMP, IPTC-IIM)
/// or into an XMP sidecar next to it (LIB-04.1, ADR 0021). Kept apart from the
/// catalog's own organisation: it is read again when the file or the sidecar
/// changes and never overwrites ratings or tags made in imgstow.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DescriptiveMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    /// Creators, joined with "; ".
    pub creator: Option<String>,
    pub copyright: Option<String>,
    /// Keywords; hierarchical keywords as paths with "/".
    pub keywords: Vec<String>,
    /// Rating as written by other programs: -1 (rejected) to 5, 0 for none.
    pub rating: Option<i8>,
    /// Capture time and position of an XMP sidecar (ADR 0052). Used only from
    /// sidecars, where they replace the file's (Apple Photos writes a changed
    /// time or place only there); embedded values are ignored.
    pub taken: Option<imgstow_domain::CaptureTime>,
    pub position: Option<(f64, f64)>,
}

impl DescriptiveMetadata {
    /// Values of `other` replace these where `other` has one (a sidecar over the
    /// file, XMP over IPTC-IIM). Keywords are replaced as a whole.
    pub fn overlay(self, other: DescriptiveMetadata) -> Self {
        Self {
            title: other.title.or(self.title),
            description: other.description.or(self.description),
            creator: other.creator.or(self.creator),
            copyright: other.copyright.or(self.copyright),
            keywords: if other.keywords.is_empty() {
                self.keywords
            } else {
                other.keywords
            },
            rating: other.rating.or(self.rating),
            taken: other.taken.or(self.taken),
            position: other.position.or(self.position),
        }
    }
}

/// An XMP sidecar next to a medium (`IMG_1.JPG.xmp` or `IMG_1.xmp`), identified
/// by path, size and modification time so that a changed sidecar is read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarFile {
    pub path: RelativeMediaPath,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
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
    /// XMP sidecar read together with the file.
    pub sidecar: Option<SidecarFile>,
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
    /// The sidecar that was read with the file's metadata, if any.
    pub sidecar: Option<SidecarFile>,
    /// The scan job that saw the file last (a resumed scan skips files it saw).
    pub last_seen_job: Option<JobId>,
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
    /// The edit the photo is shown with (ADR 0036): a token that changes with
    /// every change of that edit; absent when the photo is shown unedited.
    /// Thumbnails and previews show the edit; add it to their URL as `e` so a
    /// browser fetches the new picture after a change.
    pub edit: Option<String>,
    /// A photo that moves (ADR 0045): a Live Photo with its video file, or a
    /// Motion Photo with a video inside the file.
    pub motion: Option<MotionKind>,
}

/// How a photo carries its short video (ADR 0045).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MotionKind {
    /// A Live Photo: the video is a file of its own next to the photo.
    Live,
    /// A Motion Photo: the video is appended to the JPEG.
    Embedded,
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
    /// XMP sidecar read with this file, relative to the same storage root.
    pub sidecar_path: Option<String>,
    /// Whether imgstow's marks are in a sidecar next to this file (ADR 0038).
    pub sidecar_state: SidecarState,
    /// Why the sidecar was left unchanged, when `sidecar_state` is `failed`.
    pub sidecar_error: Option<String>,
}

/// Where the marks of a file are kept (LIB-04.2, ADR 0038).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SidecarState {
    /// Referenced folder: imgstow never writes there; the catalog and exports
    /// keep the marks.
    CatalogOnly,
    /// A change is waiting to be written.
    Pending,
    /// The sidecar has the current marks (or none is needed).
    Current,
    /// The last write was refused; see `sidecar_error`.
    Failed,
}

/// A file in a managed folder whose sidecar is due (ADR 0038).
#[derive(Debug, Clone)]
pub struct PendingSidecar {
    pub location: LocationId,
    pub asset: AssetId,
    pub root: StorageRootId,
    pub path: RelativeMediaPath,
    pub sidecar: Option<SidecarFile>,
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
    /// How a video is played and which of its codecs cannot be decoded
    /// (videos only).
    pub video: Option<crate::video::VideoInfo>,
    /// The video of a Live Photo (ADR 0045), played from the photo.
    pub live_video: Option<AssetId>,
    /// Length of the video inside a Motion Photo.
    pub motion_video_bytes: Option<u64>,
    /// Descriptive metadata from the file or its XMP sidecar (read-only here).
    pub title: Option<String>,
    pub description: Option<String>,
    pub creator: Option<String>,
    pub copyright: Option<String>,
    pub keywords: Vec<String>,
    /// Rating stored in the file or sidecar (-1 rejected, 0 none, 1 to 5).
    pub file_rating: Option<i8>,
    pub locations: Vec<AssetLocationView>,
    /// Tag paths, sorted.
    pub tags: Vec<String>,
    /// Albums containing this medium.
    pub albums: Vec<AlbumId>,
    /// Whether it is kept offline (ADR 0050).
    pub offline: crate::offline::OfflineState,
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

/// Order of a timeline. `newest` and `oldest` sort by the local (wall-clock)
/// capture time, so that every capture day forms one contiguous group
/// (ADR 0011); `manual` follows an album's own order (ADR 0023).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimelineOrder {
    #[default]
    Newest,
    Oldest,
    /// The manual order of an album (only with `album`). The timeline then has
    /// a single group with the day `""`; random access uses its offset.
    Manual,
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
    /// Text search: every term must occur in the asset's file paths, tags,
    /// albums, camera, lens or format.
    pub search: Option<SearchTerms>,
    /// Only media with a GPS position in this area (map view, LIB-02.6).
    pub area: Option<GeoArea>,
    /// Only media on this kind of storage (STO-03, ADR 0050).
    pub storage: Option<StorageFilter>,
    /// Whose stars and favourites count (ADR 0056): an account's own marks,
    /// the library's shared marks where it has none. `None`: shared marks.
    /// Set by the service from the acting account, never by a client.
    pub marks_of: Option<imgstow_domain::UserId>,
}

/// Where media are kept, for the storage filter of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StorageFilter {
    /// A present copy in a folder (local disk, external drive, NAS mount).
    Local,
    /// A present copy in object storage (S3).
    Remote,
    /// The original is in the offline store.
    OfflineCopy,
    /// No copy can be read now and there is no offline copy.
    Unreachable,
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
            && self.search.is_none()
            && self.storage.is_none()
            && self.area.is_none()
    }
}

/// A rectangle on the map in millionths of a degree (exact to about 10 cm,
/// and comparable). `west` greater than `east` crosses the 180° meridian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeoArea {
    pub south: i32,
    pub west: i32,
    pub north: i32,
    pub east: i32,
}

impl GeoArea {
    /// Parses `south,west,north,east` in degrees.
    pub fn parse(text: &str) -> Result<Self, String> {
        let values: Vec<f64> = text
            .split(',')
            .map(|v| v.trim().parse::<f64>().map_err(|_| format!("'{v}' is not a number")))
            .collect::<Result<_, _>>()?;
        let [south, west, north, east] = values[..] else {
            return Err("an area is south,west,north,east".into());
        };
        if !(-90.0..=90.0).contains(&south) || !(-90.0..=90.0).contains(&north) || south > north {
            return Err("latitudes must be -90 to 90, south not above north".into());
        }
        if !(-180.0..=180.0).contains(&west) || !(-180.0..=180.0).contains(&east) {
            return Err("longitudes must be -180 to 180".into());
        }
        let micro = |v: f64| (v * 1e6).round() as i32;
        Ok(Self {
            south: micro(south),
            west: micro(west),
            north: micro(north),
            east: micro(east),
        })
    }

    /// Bounds in degrees: south, west, north, east.
    pub fn degrees(self) -> (f64, f64, f64, f64) {
        let d = |v: i32| f64::from(v) / 1e6;
        (d(self.south), d(self.west), d(self.north), d(self.east))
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
    /// The cover: the chosen medium while it is in the album and not in the
    /// trash, otherwise the first medium in album order; none when empty.
    pub cover_id: Option<AssetId>,
    /// True when `cover_id` was chosen (rather than the first medium).
    pub cover_chosen: bool,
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
    /// `Some(Some(id))` chooses a medium of the album as cover, `Some(None)`
    /// returns to the first medium.
    pub cover: Option<Option<AssetId>>,
}

/// Moves media of an album to a new place in its manual order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumReorder {
    /// The album revision the move is based on.
    pub revision: u64,
    /// Media to move, in the order they should take.
    pub items: Vec<AssetId>,
    /// Put them before this medium (which must stay where it is); at the end
    /// when absent.
    pub before: Option<AssetId>,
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
    /// Files deleted from managed folders (removal with `delete_files`).
    #[serde(default)]
    pub files_deleted: u64,
    /// Files left in place: changed since they were cataloged, or already gone.
    #[serde(default)]
    pub files_kept: u64,
    /// Files that could not be deleted; their media stay in the trash.
    #[serde(default)]
    pub files_failed: u64,
}

/// What removing media for good would do to files (ADR 0028).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct PurgePreview {
    /// Media in the trash that would be removed.
    pub media: u64,
    /// Their copies in managed folders, which can be deleted with them.
    pub managed_files: u64,
    pub managed_bytes: u64,
    /// Their copies in referenced folders, which are never deleted.
    pub referenced_files: u64,
}

/// One entry of the deletion journal (ADR 0028).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FileDeletionEntry {
    pub asset_id: AssetId,
    pub storage_root_id: StorageRootId,
    pub relative_path: String,
    pub size_bytes: u64,
    /// `planned`, `deleted`, `gone`, `kept` or `failed`.
    pub state: String,
    pub message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// What an integrity check can find (ADR 0029).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// The catalog database reports a problem.
    Catalog,
    /// A folder cannot be reached; its files were not checked.
    Offline,
    /// A managed folder holds another folder's marker or none.
    ForeignFolder,
    /// A cataloged file is not in its folder.
    Missing,
    /// A cataloged file has another size or time than cataloged.
    Changed,
    /// Same size and time, but other content than cataloged.
    Damaged,
    /// A media file in a folder that is not in the catalog.
    Unlisted,
}

impl FindingKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Offline => "offline",
            Self::ForeignFolder => "foreign_folder",
            Self::Missing => "missing",
            Self::Changed => "changed",
            Self::Damaged => "damaged",
            Self::Unlisted => "unlisted",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "catalog" => Self::Catalog,
            "offline" => Self::Offline,
            "foreign_folder" => Self::ForeignFolder,
            "missing" => Self::Missing,
            "changed" => Self::Changed,
            "damaged" => Self::Damaged,
            "unlisted" => Self::Unlisted,
            _ => return None,
        })
    }

    /// Problems that may cost data; the others are hints.
    pub fn is_problem(self) -> bool {
        matches!(
            self,
            Self::Catalog | Self::ForeignFolder | Self::Missing | Self::Damaged
        )
    }
}

/// One finding of an integrity check, with a safe suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IntegrityFinding {
    pub kind: FindingKind,
    pub storage_root_id: Option<StorageRootId>,
    pub relative_path: Option<String>,
    pub asset_id: Option<AssetId>,
    /// What was found.
    pub detail: String,
    /// What can be done about it; nothing is done automatically.
    pub suggestion: String,
}

/// Findings of an integrity check: counts per kind and the first findings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct IntegrityReport {
    pub counts: Vec<FindingCount>,
    pub findings: Vec<IntegrityFinding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct FindingCount {
    pub kind: FindingKind,
    pub count: u64,
}

/// A cataloged file of a storage root, as the integrity check reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogedFile {
    pub asset_id: AssetId,
    pub location_id: LocationId,
    pub relative_path: RelativeMediaPath,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
    pub content_sha256: String,
    pub presence: Presence,
}

/// A copy of a trashed medium in a managed folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedCopy {
    pub asset_id: AssetId,
    pub storage_root_id: StorageRootId,
    pub relative_path: RelativeMediaPath,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
}

/// Outcome of deleting one file from a managed folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDeletion {
    Deleted,
    /// The file was not there any more.
    Gone,
    /// Size or modification time differ from the catalog: not the cataloged file.
    Changed,
}

/// A file removed from the catalog that scans leave out while it is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExcludedFile {
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
}

// ----- duplicates (LIB-03.5) ---------------------------------------------------------

/// Bit-identical duplicates of a library (media outside the trash).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct DuplicateSummary {
    /// Groups of media with the same content (not ignored).
    pub groups: u64,
    /// Media beyond the first in each group.
    pub extra: u64,
    /// Size of those extra media.
    pub extra_bytes: u64,
    /// Groups marked as intended.
    pub ignored: u64,
}

/// A group of catalog entries found by the catalog (ids only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKey {
    pub sha256: String,
    pub size_bytes: u64,
    pub assets: Vec<AssetId>,
    pub ignored: bool,
}

/// Media with the same content, with everything needed to compare them.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DuplicateGroup {
    pub sha256: String,
    pub size_bytes: u64,
    pub ignored: bool,
    /// The medium suggested to keep (a suggestion only; nothing happens without a decision).
    pub suggested: AssetId,
    pub assets: Vec<AssetDetail>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DuplicatePage {
    pub groups: Vec<DuplicateGroup>,
    /// Opaque cursor for the next page; absent on the last page.
    pub next_cursor: Option<String>,
}

/// The user's decision for one group: keep one medium, move the others to the trash.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateDecision {
    pub sha256: String,
    pub keep: AssetId,
    /// Media of the group to move to the trash (at least one).
    pub trash: Vec<AssetId>,
}

#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct DuplicateResolution {
    /// Groups resolved as decided.
    pub resolved: u64,
    /// Media moved to the trash.
    pub trashed: u64,
    /// Groups left unchanged because they changed meanwhile (reload and decide again).
    pub stale: Vec<String>,
}

// ----- map (LIB-02.6, ADR 0040) ----------------------------------------------------

/// Media close together on the map at the current zoom, shown as one marker.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MapCluster {
    /// Mean position of the media, in degrees.
    pub latitude: f64,
    pub longitude: f64,
    pub count: u64,
    /// The most recent medium, shown on the marker.
    pub asset: AssetId,
    /// Its shown edit (as `AssetSummary::edit`), for the thumbnail URL.
    pub edit: Option<String>,
    /// The cell this marker stands for: `south,west,north,east`, ready to
    /// use as the timeline's `area`.
    pub area: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MapView {
    pub clusters: Vec<MapCluster>,
    /// Media of the filter with a position (anywhere).
    pub located: u64,
    /// Media of the filter without a position.
    pub unlocated: u64,
}

/// Where the map's background comes from. Nothing is loaded from the
/// internet until the user chooses a provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub enum MapTiles {
    /// Only the world outline built into imgstow (offline).
    #[default]
    Offline,
    /// OpenStreetMap's standard tiles (worldwide; light use only).
    #[serde(rename = "openstreetmap")]
    OpenStreetMap,
    /// swisstopo's national map (Switzerland and its surroundings).
    Swisstopo,
    /// Another provider: an `https://` URL with `{z}`, `{x}` and `{y}`.
    Custom { url_template: String, attribution: String },
}

/// The map settings as the web interface uses them.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MapSettings {
    pub tiles: MapTiles,
    /// The tile URL to load, absent when offline.
    pub url_template: Option<String>,
    /// The credit to show on the map (required by the providers).
    pub attribution: Option<String>,
    pub max_zoom: u8,
}

// ----- similar photos (LIB-03.5, ADR 0039) ----------------------------------------

/// A photo content still to be hashed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnhashedPhoto {
    pub sha256: String,
    pub library: LibraryId,
    /// A medium with this content (its thumbnail is hashed).
    pub asset: AssetId,
}

/// A hashed content and its media outside the trash, with their capture sort key.
#[derive(Debug, Clone)]
pub struct SimilarCandidate {
    pub sha256: String,
    pub dhash: u64,
    pub assets: Vec<(AssetId, String)>,
}

/// How far the background hashing of a library's photos is.
#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
pub struct SimilarProgress {
    /// Photo contents compared so far.
    pub hashed: u64,
    /// Photo contents still to be compared (in the background).
    pub pending: u64,
    /// Photo contents that cannot be compared (for example, unreadable pictures).
    pub failed: u64,
}

/// How alike photos must be to form a group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SimilarLevel {
    /// The same picture resized, recompressed or slightly changed.
    #[default]
    Close,
    /// Also pictures taken moments apart (series) or edited more strongly.
    Loose,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SimilarSummary {
    /// Groups of similar photos (not marked as checked).
    pub groups: u64,
    /// Media in those groups.
    pub media: u64,
    /// Groups marked as checked.
    pub ignored: u64,
    pub progress: SimilarProgress,
}

/// Photos that look alike. Similarity is no proof of identity: the user decides.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SimilarGroup {
    /// Identifies the group in this listing (its first content hash).
    pub key: String,
    /// Content hashes in the group; marking it as checked marks these.
    pub contents: Vec<String>,
    pub ignored: bool,
    /// Media outside the trash, newest first (at most 50 shown).
    pub assets: Vec<AssetDetail>,
    /// Media in the group, including those not shown.
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SimilarPage {
    pub groups: Vec<SimilarGroup>,
    /// Opaque cursor for the next page; absent on the last page.
    pub next_cursor: Option<String>,
}

// ----- metadata export (LIB-04.4) ------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportStatus {
    Running,
    Finished,
    Failed,
    Cancelled,
}

impl ExportStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "running" => Some(Self::Running),
            "finished" => Some(Self::Finished),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// A metadata export: where it is written and how far it got.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Export {
    pub id: ExportId,
    pub library_id: LibraryId,
    pub job_id: JobId,
    /// Metadata (with or without originals) or rendered photos.
    pub kind: ExportKind,
    /// Folder chosen for the export.
    pub parent: String,
    /// Name of the export folder inside `parent`.
    pub folder: String,
    pub status: ExportStatus,
    pub include_trashed: bool,
    /// A full export: originals are copied too.
    pub include_originals: bool,
    /// Media written.
    pub assets: u64,
    /// Files written (data files and XMP sidecars).
    pub files: u64,
    pub bytes: u64,
    pub message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub finished_at: Option<OffsetDateTime>,
}

/// What an export contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportKind {
    /// The documented metadata format, optionally with the originals (LIB-04.4).
    #[default]
    Metadata,
    /// Rendered photos with their edits applied (EDIT-01).
    Photos,
    /// Converted videos with their edits applied (VID-01.2).
    Videos,
}

impl ExportKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Photos => "photos",
            Self::Videos => "videos",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "metadata" => Some(Self::Metadata),
            "photos" => Some(Self::Photos),
            "videos" => Some(Self::Videos),
            _ => None,
        }
    }
}

/// One file of a medium as the catalog knows it (export rows).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportLocationRow {
    pub root_id: StorageRootId,
    pub relative_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub presence: Presence,
}

/// A medium with everything a metadata export contains, read in id order.
#[derive(Debug, Clone)]
pub struct ExportAssetRow {
    pub id: AssetId,
    pub kind: MediaKind,
    pub format: MediaFormat,
    pub capture_local: String,
    pub capture_offset: Option<String>,
    pub capture_source: CaptureTimeSource,
    /// Stored (sensor) dimensions and the EXIF orientation.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u16>,
    pub duration_ms: Option<u64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub rating: u8,
    pub favorite: bool,
    pub flag: Flag,
    pub trashed_at: Option<OffsetDateTime>,
    pub revision: u64,
    pub tags: Vec<String>,
    pub albums: Vec<AlbumId>,
    pub locations: Vec<ExportLocationRow>,
}

// ----- managed import (LIB-01.2, IMP-01, CAT-05) ----------------------------------

/// How imported files are organized in the managed folder (by local capture
/// time, then the original file name).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportLayout {
    /// `2024/03/IMG_0001.jpg`
    #[default]
    YearMonth,
    /// `2024/03/17/IMG_0001.jpg`
    YearMonthDay,
    /// `2024/IMG_0001.jpg`
    Year,
    /// `IMG_0001.jpg`
    Flat,
}

impl ImportLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::YearMonth => "year_month",
            Self::YearMonthDay => "year_month_day",
            Self::Year => "year",
            Self::Flat => "flat",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "year_month" => Some(Self::YearMonth),
            "year_month_day" => Some(Self::YearMonthDay),
            "year" => Some(Self::Year),
            "flat" => Some(Self::Flat),
            _ => None,
        }
    }
    /// Folder for a local capture time `YYYY-MM-DDTHH:MM:SS` (empty for flat).
    pub fn folder(self, capture_local: &str) -> String {
        let (y, m, d) = (
            capture_local.get(0..4).unwrap_or("0000"),
            capture_local.get(5..7).unwrap_or("00"),
            capture_local.get(8..10).unwrap_or("00"),
        );
        match self {
            Self::YearMonth => format!("{y}/{m}"),
            Self::YearMonthDay => format!("{y}/{m}/{d}"),
            Self::Year => y.to_owned(),
            Self::Flat => String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    /// The plan job walks and hashes the source.
    Planning,
    /// The plan is ready for review; nothing was copied yet (or a copy was
    /// cancelled or interrupted and can be resumed).
    Planned,
    Copying,
    Finished,
    /// Planning failed; the import can only be discarded.
    Failed,
    Discarded,
}

impl ImportStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planning => "planning",
            Self::Planned => "planned",
            Self::Copying => "copying",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Discarded => "discarded",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "planning" => Some(Self::Planning),
            "planned" => Some(Self::Planned),
            "copying" => Some(Self::Copying),
            "finished" => Some(Self::Finished),
            "failed" => Some(Self::Failed),
            "discarded" => Some(Self::Discarded),
            _ => None,
        }
    }
}

/// What the plan intends for a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportAction {
    Copy,
    /// The same content is already in the library (or earlier in this import).
    Duplicate,
    /// The file could not be read while planning.
    Error,
}

impl ImportAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Duplicate => "duplicate",
            Self::Error => "error",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "copy" => Some(Self::Copy),
            "duplicate" => Some(Self::Duplicate),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// Journal state of one file (CAT-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportItemState {
    Planned,
    /// Copied into the staging area and verified against the planned checksum.
    Staged,
    /// Visible at its target path; the catalog entry is not written yet.
    Published,
    /// In the catalog; done.
    Committed,
    /// Not copied (duplicate or planning error).
    Skipped,
    Failed,
}

impl ImportItemState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Staged => "staged",
            Self::Published => "published",
            Self::Committed => "committed",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "planned" => Some(Self::Planned),
            "staged" => Some(Self::Staged),
            "published" => Some(Self::Published),
            "committed" => Some(Self::Committed),
            "skipped" => Some(Self::Skipped),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Counts of an import plan and its progress.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct ImportSummary {
    pub files: u64,
    pub bytes: u64,
    pub photos: u64,
    pub raws: u64,
    pub videos: u64,
    /// Files to copy and their size.
    pub to_copy: u64,
    pub copy_bytes: u64,
    pub duplicates: u64,
    /// Files to copy under a changed name because the name was taken.
    pub renamed: u64,
    /// Files that could not be read while planning.
    pub unreadable: u64,
    pub committed: u64,
    pub failed: u64,
    /// Files to copy with an XMP sidecar that comes along (ADR 0052).
    pub sidecars: u64,
    /// File formats with their counts, most frequent first.
    pub formats: Vec<FormatCount>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Import {
    pub id: ImportId,
    pub library_id: LibraryId,
    pub target_root_id: StorageRootId,
    pub source: String,
    /// A folder, or a Google Takeout export (ADR 0051).
    pub source_kind: ImportSourceKind,
    /// Counts of a Takeout import.
    pub takeout: Option<crate::takeout::TakeoutSummary>,
    /// Folder the media are read from when it is not `source`: the Google
    /// Photos folder of an export.
    #[serde(skip)]
    pub media_root: Option<String>,
    /// imgstow's folder for extracted archives, removed when the import is over.
    #[serde(skip)]
    pub extract_dir: Option<String>,
    /// An imgstow full export as the source (ADR 0053).
    pub export: Option<crate::export_import::ImportedExport>,
    /// SHA-256 of that export's manifest, applied after the copy.
    #[serde(skip)]
    pub export_manifest: Option<String>,
    pub layout: ImportLayout,
    pub status: ImportStatus,
    pub plan_job_id: Option<JobId>,
    pub copy_job_id: Option<JobId>,
    pub message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    pub summary: ImportSummary,
}

/// What an import reads from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportSourceKind {
    #[default]
    Folder,
    /// A Google Takeout export: archives or an extracted folder (ADR 0051).
    Takeout,
}

impl ImportSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Takeout => "takeout",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "folder" => Some(Self::Folder),
            "takeout" => Some(Self::Takeout),
            _ => None,
        }
    }
}

/// One file of an import, as planned and as far as it got.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ImportItem {
    pub seq: u64,
    pub source_path: String,
    pub format: MediaFormat,
    pub size_bytes: u64,
    pub capture_local: Option<String>,
    pub action: ImportAction,
    pub duplicate_of: Option<AssetId>,
    pub target_path: Option<String>,
    pub renamed: bool,
    pub state: ImportItemState,
    pub message: Option<String>,
    pub asset_id: Option<AssetId>,
}

/// A planned file before it is stored (written by the plan job).
#[derive(Debug, Clone)]
pub struct NewImportItem {
    pub seq: u64,
    pub id: uuid::Uuid,
    pub source_path: RelativeMediaPath,
    pub format: MediaFormat,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
    pub sha256: Option<String>,
    pub capture_local: Option<String>,
    pub action: ImportAction,
    pub duplicate_of: Option<AssetId>,
    pub target_path: Option<RelativeMediaPath>,
    pub renamed: bool,
    pub message: Option<String>,
    /// XMP sidecar next to the source file, taken along (ADR 0052).
    pub sidecar: Option<RelativeMediaPath>,
}

/// An item the copy job works on, with what the journal needs.
#[derive(Debug, Clone)]
pub struct JournalItem {
    pub seq: u64,
    pub id: uuid::Uuid,
    pub source_path: RelativeMediaPath,
    pub format: MediaFormat,
    pub size_bytes: u64,
    pub sha256: String,
    pub target_path: RelativeMediaPath,
    pub state: ImportItemState,
    pub sidecar: Option<RelativeMediaPath>,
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
    /// Dry run of an import: walks and hashes the source, plans every operation.
    ImportPlan,
    /// Copy of a planned import into a managed folder.
    Import,
    /// Metadata-only export of a library into a new folder.
    Export,
    /// An imgstow export applied to a library (ratings, tags, albums).
    ApplyExport,
    /// Integrity check of a library's catalog and folders (ADR 0029).
    Integrity,
    /// Export of rendered photos with their edits (ADR 0035).
    PhotoExport,
    /// An edit preset applied to many photos (ADR 0037).
    ApplyPreset,
    /// Export of converted videos with their edits (ADR 0044); progress
    /// counts thousandths of videos.
    VideoExport,
    /// Media copied or moved to other storage (ADR 0049).
    Transfer,
    /// Originals of pinned media copied into the offline store (ADR 0050).
    OfflineSync,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scan => "scan",
            Self::ImportPlan => "import_plan",
            Self::Import => "import",
            Self::Export => "export",
            Self::ApplyExport => "apply_export",
            Self::Integrity => "integrity",
            Self::PhotoExport => "photo_export",
            Self::ApplyPreset => "apply_preset",
            Self::VideoExport => "video_export",
            Self::Transfer => "transfer",
            Self::OfflineSync => "offline_sync",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "scan" => Some(Self::Scan),
            "import_plan" => Some(Self::ImportPlan),
            "import" => Some(Self::Import),
            "export" => Some(Self::Export),
            "apply_export" => Some(Self::ApplyExport),
            "integrity" => Some(Self::Integrity),
            "photo_export" => Some(Self::PhotoExport),
            "apply_preset" => Some(Self::ApplyPreset),
            "video_export" => Some(Self::VideoExport),
            "transfer" => Some(Self::Transfer),
            "offline_sync" => Some(Self::OfflineSync),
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

/// The organisation of a library in bulk (a few queries instead of one per
/// medium), used to plan applying an export.
#[derive(Debug, Clone, Default)]
pub struct OrganisationSnapshot {
    pub assets: std::collections::HashMap<AssetId, AssetMarks>,
    /// Tag paths per asset.
    pub tags: std::collections::HashMap<AssetId, Vec<String>>,
    /// Content checksum of every file → the assets with that content.
    pub content: std::collections::HashMap<String, Vec<AssetId>>,
    pub album_items: std::collections::HashSet<(AlbumId, AssetId)>,
}

/// Revision and marks of one asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetMarks {
    pub revision: u64,
    pub rating: u8,
    pub favorite: bool,
    pub flag: Flag,
}
