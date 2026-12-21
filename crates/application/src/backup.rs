//! Backups of the catalog (OPS-01.1, ADR 0061). A backup is a folder of its
//! own with a consistent snapshot of the catalog and a manifest: size and
//! SHA-256 of the snapshot, its schema version and the rows of every table,
//! so that a restore can prove it got everything back.
//!
//! The catalog holds all organisation: libraries, folders and buckets (without
//! credentials), media, ratings, flags, tags, albums, smart albums, edits and
//! presets, accounts (password hashes), members, personal marks, share links
//! (token hashes) and settings. Left out on purpose:
//! - S3 credentials (`secrets/`): kept apart, entered again after a restore;
//! - sessions: everybody signs in again;
//! - thumbnails and previews: made again from the originals;
//! - the originals: they stay in their storage (copies through transfers,
//!   ADR 0049).

use crate::service::App;
use crate::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use tokio::io::AsyncReadExt;

/// Version of the backup layout this build writes and reads.
pub const BACKUP_FORMAT: u32 = 1;
/// The snapshot's file name inside a backup folder.
pub const CATALOG_FILE: &str = "catalog.sqlite3";
/// The catalog of a backup from PostgreSQL: a `pg_dump` archive (ADR 0063).
pub const PG_CATALOG_FILE: &str = "catalog.pgdump";
/// The manifest's file name inside a backup folder.
pub const MANIFEST_FILE: &str = "manifest.json";

/// What a snapshot file contains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SnapshotSummary {
    /// The last migration applied to it.
    pub schema_version: i64,
    /// Rows per table (without sessions).
    pub tables: BTreeMap<String, u64>,
    /// Findings of SQLite's integrity check; empty when sound.
    pub problems: Vec<String>,
}

/// `manifest.json` of a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BackupManifest {
    pub format: u32,
    /// imgstow version that wrote the backup.
    pub imgstow_version: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    pub catalog: BackupFile,
    pub schema_version: i64,
    /// Rows per table of the snapshot (without sessions).
    pub tables: BTreeMap<String, u64>,
    /// What the backup leaves out on purpose, for people reading it.
    pub not_included: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BackupFile {
    pub name: String,
    pub size: u64,
    /// SHA-256, lowercase hex.
    pub sha256: String,
}

/// A backup that was written.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BackupReport {
    /// The backup folder on the machine of the service.
    pub path: String,
    pub manifest: BackupManifest,
}

/// What a backup leaves out, in its manifest.
fn not_included() -> Vec<String> {
    [
        "S3 credentials: enter them again after a restore",
        "sessions: everybody signs in again",
        "thumbnails and previews: made again from the originals",
        "originals: they stay in their storage; copy them with transfers or a backup of that storage",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

impl App {
    /// Folders for backups that the folder policy does not cover (canonical
    /// paths; set once at start-up, ADR 0061).
    pub fn set_backup_roots(&self, roots: Vec<PathBuf>) {
        let _ = self.inner.backup_roots.set(roots);
    }

    /// Writes a backup of the catalog into a new folder below `target`: a
    /// backup root or a folder the folder policy allows (ADR 0061).
    pub async fn create_backup(&self, target: &str) -> AppResult<BackupReport> {
        let canonical = self.inner.storage.resolve_folder(target).await?;
        let in_backup_root = self
            .inner
            .backup_roots
            .get()
            .is_some_and(|roots| roots.iter().any(|r| canonical.starts_with(r)));
        if !in_backup_root {
            self.check_folder_policy(&canonical)?;
        }
        let now = OffsetDateTime::now_utc();
        let stamp = format!(
            "imgstow-backup-{:04}{:02}{:02}-{:02}{:02}{:02}",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        let folder = unique_folder(&canonical, &stamp)?;
        let result = self.write_backup(&folder, now).await;
        if result.is_err() {
            // Leave no half backup behind.
            let _ = std::fs::remove_dir_all(&folder);
        }
        let manifest = result?;
        let path = folder.to_string_lossy().into_owned();
        self.inner
            .catalog
            .append_audit(
                "backup.create",
                &path,
                serde_json::json!({ "size": manifest.catalog.size, "schema_version": manifest.schema_version }),
            )
            .await?;
        Ok(BackupReport { path, manifest })
    }

    async fn write_backup(&self, folder: &Path, now: OffsetDateTime) -> AppResult<BackupManifest> {
        let snapshot = folder.join(self.inner.catalog.snapshot_file());
        let summary = self.inner.catalog.snapshot_to(&snapshot).await?;
        if !summary.problems.is_empty() {
            return Err(AppError::Internal(format!(
                "the catalog snapshot is damaged: {}",
                summary.problems.join("; ")
            )));
        }
        restrict(&snapshot);
        let manifest = BackupManifest {
            format: BACKUP_FORMAT,
            imgstow_version: env!("CARGO_PKG_VERSION").to_owned(),
            created_at: now,
            catalog: describe_file(&snapshot).await?,
            schema_version: summary.schema_version,
            tables: summary.tables,
            not_included: not_included(),
        };
        let json = serde_json::to_vec_pretty(&manifest).map_err(AppError::internal)?;
        let path = folder.join(MANIFEST_FILE);
        tokio::fs::write(&path, json).await.map_err(AppError::internal)?;
        restrict(&path);
        Ok(manifest)
    }
}

/// A new folder `stamp` (or `stamp-2`, …) below `parent`, private to the user.
fn unique_folder(parent: &Path, stamp: &str) -> AppResult<PathBuf> {
    for n in 1..100 {
        let name = if n == 1 {
            stamp.to_owned()
        } else {
            format!("{stamp}-{n}")
        };
        let folder = parent.join(name);
        match std::fs::create_dir(&folder) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
                }
                return Ok(folder);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(AppError::InvalidInput(format!(
                    "cannot write a backup into {}: {err}",
                    parent.display()
                )));
            }
        }
    }
    Err(AppError::Conflict("too many backups with the same time stamp".into()))
}

/// The catalog holds password hashes and private metadata: owner only.
fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Size and SHA-256 of a file.
pub async fn describe_file(path: &Path) -> AppResult<BackupFile> {
    let mut file = tokio::fs::File::open(path).await.map_err(AppError::internal)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer).await.map_err(AppError::internal)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buffer[..n]);
    }
    Ok(BackupFile {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size,
        sha256: hex::encode(hasher.finalize()),
    })
}
