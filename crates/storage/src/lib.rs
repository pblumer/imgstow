//! Storage provider for local folders and mounted network shares (NAS).
//!
//! Safety rules:
//! * Originals are only opened for reading. This adapter has no code path that
//!   writes, renames or deletes below a storage root.
//! * Symbolic links are never followed while walking; links are skipped.
//! * Every path handed to callers is canonicalised and must stay inside the
//!   canonical root (no `..` or symlink escape). If the root itself now
//!   resolves somewhere else than when it was registered, it is treated as
//!   unavailable.
//! * Hidden entries and well-known system folders (NAS indexes, recycle bins)
//!   are skipped.
//!
//! Remaining limitation: between the confinement check and the moment an
//! external tool opens the file, a component could be replaced by a symlink
//! (TOCTOU). Exploiting this requires write access to the referenced folder;
//! handle-based opening is planned with the managed library (M1).

use async_trait::async_trait;
use imgstow_application::model::StorageRoot;
use imgstow_application::ports::{DiscoveredFile, ScanEvent, StorageCapabilities, StorageProvider};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AccessMode, MediaFormat, RelativeMediaPath};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use time::OffsetDateTime;
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

/// Version of the capability description returned by this provider.
pub const CAPABILITIES_VERSION: u32 = 1;

/// Folder names that hold system or NAS bookkeeping data, never user media.
const SYSTEM_FOLDERS: &[&str] = &[
    "@eadir",                    // Synology thumbnails/index
    "#recycle",                  // Synology recycle bin
    "#snapshot",                 // Synology snapshots
    "@recycle",                  // QNAP recycle bin
    ".@__thumb",                 // QNAP thumbnails (also hidden)
    "$recycle.bin",              // Windows recycle bin
    "system volume information", // Windows
    "lost+found",                // ext file systems
];

const HASH_BUFFER: usize = 1 << 20;

/// Local file system provider.
#[derive(Debug, Clone, Default)]
pub struct FilesystemStorage;

impl FilesystemStorage {
    pub fn new() -> Self {
        Self
    }
}

fn io_err(context: &str, err: std::io::Error) -> AppError {
    match err.kind() {
        std::io::ErrorKind::NotFound => AppError::NotFound(format!("{context}: {err}")),
        std::io::ErrorKind::PermissionDenied => AppError::Forbidden(format!("{context}: {err}")),
        _ => AppError::Internal(format!("{context}: {err}")),
    }
}

/// Canonical root, verified to be the folder that was registered.
fn canonical_root(root: &StorageRoot) -> AppResult<PathBuf> {
    let registered = Path::new(&root.location);
    let canonical = registered
        .canonicalize()
        .map_err(|e| AppError::Unavailable(format!("folder '{}' is not reachable: {e}", root.display_name)))?;
    if canonical != registered {
        return Err(AppError::Unavailable(format!(
            "folder '{}' now resolves to a different location; it is treated as unavailable",
            root.display_name
        )));
    }
    if !canonical.is_dir() {
        return Err(AppError::Unavailable(format!(
            "'{}' is no longer a folder",
            root.display_name
        )));
    }
    Ok(canonical)
}

/// Resolves a relative media path below the root and enforces confinement.
fn confined_file(root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<PathBuf> {
    let base = canonical_root(root)?;
    let mut candidate = base.clone();
    for component in path.components() {
        // RelativeMediaPath already rejects '.', '..' and empty components;
        // re-check that each component is a single normal path element.
        let mut parts = Path::new(component).components();
        match (parts.next(), parts.next()) {
            (Some(Component::Normal(_)), None) => candidate.push(component),
            _ => {
                return Err(AppError::InvalidInput(format!(
                    "invalid path component in '{}'",
                    path.as_str()
                )));
            }
        }
    }
    let resolved = candidate
        .canonicalize()
        .map_err(|e| io_err(&format!("cannot open '{}'", path.as_str()), e))?;
    if !resolved.starts_with(&base) {
        return Err(AppError::Forbidden(format!(
            "'{}' points outside its folder",
            path.as_str()
        )));
    }
    if !resolved.is_file() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a regular file",
            path.as_str()
        )));
    }
    Ok(resolved)
}

fn to_offset_datetime(time: std::time::SystemTime) -> Option<OffsetDateTime> {
    Some(OffsetDateTime::from(time))
}

fn is_skipped_folder(name: &str) -> bool {
    let lower = name.to_lowercase();
    SYSTEM_FOLDERS.contains(&lower.as_str())
}

/// Builds a relative media path from a path relative to the root.
fn relative_media_path(relative: &Path) -> Result<RelativeMediaPath, String> {
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => {
                parts.push(name.to_str().ok_or_else(|| "the name is not valid UTF-8".to_owned())?);
            }
            other => return Err(format!("unexpected path component {other:?}")),
        }
    }
    RelativeMediaPath::from_components(parts).map_err(|e| e.to_string())
}

fn display(relative: &Path) -> String {
    relative.to_string_lossy().replace('\\', "/")
}

/// Walks `base` synchronously; runs on a blocking thread.
fn walk(base: &Path, events: &Sender<ScanEvent>, cancel: &CancellationToken) -> AppResult<()> {
    let send = |event: ScanEvent| events.blocking_send(event).is_ok();
    let walker = walkdir::WalkDir::new(base)
        .follow_links(false)
        .follow_root_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            !(entry.is_hidden() || (entry.file_type().is_dir() && is_skipped_folder(&name)))
        });
    for result in walker {
        if cancel.is_cancelled() {
            return Ok(());
        }
        let entry = match result {
            Ok(entry) => entry,
            Err(err) => {
                let item = err
                    .path()
                    .and_then(|p| p.strip_prefix(base).ok())
                    .map(display)
                    .unwrap_or_else(|| ".".to_owned());
                let message = match err.io_error() {
                    Some(io) => format!("could not be read: {io}"),
                    None => format!("could not be read: {err}"),
                };
                if !send(ScanEvent::Problem { item, message }) {
                    return Ok(());
                }
                continue;
            }
        };
        let file_type = entry.file_type();
        if entry.path_is_symlink() || file_type.is_symlink() || !file_type.is_file() {
            // Folders are descended into; links, devices, sockets etc. are ignored.
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        let Some(format) = MediaFormat::from_file_name(&name) else {
            continue;
        };
        let relative = entry.relative_path().to_path_buf();
        let path = match relative_media_path(&relative) {
            Ok(path) => path,
            Err(reason) => {
                let event = ScanEvent::Skipped {
                    item: display(&relative),
                    message: format!("not cataloged: {reason}"),
                };
                if !send(event) {
                    return Ok(());
                }
                continue;
            }
        };
        let event = match entry.metadata() {
            Ok(meta) => ScanEvent::File(DiscoveredFile {
                path,
                format,
                size_bytes: meta.len(),
                modified_at: meta.modified().ok().and_then(to_offset_datetime),
            }),
            Err(err) => ScanEvent::Problem {
                item: path.as_str().to_owned(),
                message: format!("file information could not be read: {err}"),
            },
        };
        if !send(event) {
            return Ok(());
        }
    }
    Ok(())
}

fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Internal(format!("storage worker failed: {e}")))?
}

#[async_trait]
impl StorageProvider for FilesystemStorage {
    fn capabilities(&self, access: AccessMode) -> StorageCapabilities {
        // Writing into managed folders arrives with the managed library (M1);
        // until then no root is writable, whatever its access mode.
        let _ = access;
        StorageCapabilities {
            version: CAPABILITIES_VERSION,
            read: true,
            write: false,
            delete: false,
            range_read: true,
            list: true,
            atomic_rename: false,
            local_path_access: true,
        }
    }

    async fn resolve_folder(&self, location: &str) -> AppResult<PathBuf> {
        let location = location.trim();
        if location.is_empty() {
            return Err(AppError::InvalidInput("no folder was given".into()));
        }
        let path = PathBuf::from(location);
        if !path.is_absolute() {
            return Err(AppError::InvalidInput(
                "the folder must be given as an absolute path".into(),
            ));
        }
        blocking(move || {
            let canonical = path
                .canonicalize()
                .map_err(|e| io_err(&format!("folder '{}' cannot be opened", path.display()), e))?;
            if !canonical.is_dir() {
                return Err(AppError::InvalidInput(format!(
                    "'{}' is not a folder",
                    canonical.display()
                )));
            }
            if canonical.parent().is_none() {
                return Err(AppError::InvalidInput(
                    "the root of a file system cannot be added; choose a folder with your photos".into(),
                ));
            }
            std::fs::read_dir(&canonical)
                .map_err(|e| io_err(&format!("folder '{}' cannot be read", canonical.display()), e))?;
            Ok(canonical)
        })
        .await
    }

    async fn check_available(&self, root: &StorageRoot) -> AppResult<()> {
        let root = root.clone();
        blocking(move || {
            let base = canonical_root(&root)?;
            std::fs::read_dir(&base)
                .map(|_| ())
                .map_err(|e| AppError::Unavailable(format!("folder '{}' cannot be read: {e}", root.display_name)))
        })
        .await
    }

    async fn scan(&self, root: &StorageRoot, events: Sender<ScanEvent>, cancel: CancellationToken) -> AppResult<()> {
        let root = root.clone();
        blocking(move || {
            let base = canonical_root(&root)?;
            walk(&base, &events, &cancel)
        })
        .await
    }

    async fn sha256(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<String> {
        let root = root.clone();
        let path = path.clone();
        blocking(move || {
            let file = confined_file(&root, &path)?;
            hash_file(&file).map_err(|e| io_err(&format!("cannot read '{}'", path.as_str()), e))
        })
        .await
    }

    async fn local_file(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<PathBuf> {
        let root = root.clone();
        let path = path.clone();
        blocking(move || confined_file(&root, &path)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_folders_are_case_insensitive() {
        assert!(is_skipped_folder("@eaDir"));
        assert!(is_skipped_folder("$RECYCLE.BIN"));
        assert!(!is_skipped_folder("Holidays"));
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        let p = relative_media_path(Path::new("2023/Trip/img.jpg")).unwrap();
        assert_eq!(p.as_str(), "2023/Trip/img.jpg");
        assert!(relative_media_path(Path::new("../x.jpg")).is_err());
    }
}
