//! Domain model of imgstow.
//!
//! This crate contains only pure types and rules. It performs no I/O and has no
//! dependency on storage, database or UI technology.

pub mod edit;
pub mod filter;
pub mod ids;
pub mod media;
pub mod organize;
pub mod path;
pub mod search;
pub mod time;

pub use edit::{EditRecipe, MIN_CLIP_MS, RECIPE_VERSION, RecipeError, VideoEdit};
pub use filter::{FilterError, ScanFilter};
pub use ids::{
    AlbumId, AssetId, EditPresetId, EditVariantId, ExportId, ImportId, JobId, LibraryId, LocationId, SessionId,
    ShareLinkId, SmartAlbumId, StorageRootId, TagId, TransferId, UploadId, UserId,
};
pub use media::{MediaFormat, MediaKind};
pub use organize::{AlbumName, AlbumNameError, Flag, MAX_ALBUM_DEPTH, MAX_RATING, TagError, TagPath};
pub use path::{RelativeMediaPath, RelativePathError};
pub use search::{SearchError, SearchTerms};
pub use time::{CaptureTime, CaptureTimeSource};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How imgstow may treat the original bytes below a storage root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    /// Originals are referenced in place and never modified, moved or deleted.
    ReadOnly,
    /// imgstow manages the content below this root (managed library; M1+).
    ReadWrite,
}

impl AccessMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::ReadWrite => "read_write",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "read_only" => Some(Self::ReadOnly),
            "read_write" => Some(Self::ReadWrite),
            _ => None,
        }
    }
}

/// Reachability of a storage root as last observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Unknown,
    Online,
    /// The root could not be reached (unplugged drive, unmounted share). Assets
    /// below an offline root are never treated as deleted.
    Offline,
}

impl Availability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Online => "online",
            Self::Offline => "offline",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "unknown" => Some(Self::Unknown),
            "online" => Some(Self::Online),
            "offline" => Some(Self::Offline),
            _ => None,
        }
    }
}

/// Presence of one physical copy (location) of an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    /// Seen during the last completed scan.
    Present,
    /// Not found during a completed scan of a reachable root. Never purged
    /// automatically.
    Missing,
}

impl Presence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Missing => "missing",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "present" => Some(Self::Present),
            "missing" => Some(Self::Missing),
            _ => None,
        }
    }
}

/// Lifecycle state of a durable job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Succeeded,
    /// Finished, but some items failed. See the job's item errors.
    CompletedWithErrors,
    Failed,
    Cancelled,
    /// The process ended while the job was running. The job can be re-run;
    /// scans are idempotent (and can be resumed, ADR 0024).
    Interrupted,
    /// Stopped on request; a scan can be resumed where it stopped (ADR 0024).
    Paused,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::CompletedWithErrors => "completed_with_errors",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Paused => "paused",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "succeeded" => Self::Succeeded,
            "completed_with_errors" => Self::CompletedWithErrors,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "interrupted" => Self::Interrupted,
            "paused" => Self::Paused,
            _ => return None,
        })
    }

    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}
