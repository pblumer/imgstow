//! Storage provider for local folders and mounted network shares (NAS).
//!
//! Safety rules:
//! * Below read-only (referenced) roots, files are only opened for reading.
//!   Writes happen only below managed roots (`read_write`), only through the
//!   staging protocol (see `stage_copy` and `publish_staged`), and never
//!   replace an existing file. Nothing is ever deleted except the adapter's own
//!   staging files.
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
use imgstow_application::model::{FileDeletion, SidecarFile, StorageRoot};
use imgstow_application::ports::{
    DiscoveredFile, ExportFileSum, ExportWrite, RootMarker, ScanEvent, StorageCapabilities, StorageProvider,
};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AccessMode, MediaFormat, RelativeMediaPath, StorageRootId};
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

/// Hidden work area inside a managed root (skipped by scans as a hidden folder).
pub const WORK_DIR: &str = ".imgstow";
const STAGING_DIR: &str = "staging";
/// Identity marker of a managed root inside [`WORK_DIR`] (ADR 0027).
const ROOT_ID_FILE: &str = "root-id";
/// Name prefix of the write probe.
const PROBE_PREFIX: &str = ".imgstow-probe-";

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
    let canonical = dunce::canonicalize(registered)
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
    let resolved =
        dunce::canonicalize(candidate).map_err(|e| io_err(&format!("cannot open '{}'", path.as_str()), e))?;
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

/// Requires a managed root: writes are refused below referenced folders.
fn writable_root(root: &StorageRoot) -> AppResult<PathBuf> {
    if root.access_mode != AccessMode::ReadWrite {
        return Err(AppError::Forbidden(format!(
            "'{}' is a referenced folder; imgstow never writes there",
            root.display_name
        )));
    }
    canonical_root(root)
}

/// Path of a staging file. The name is generated by imgstow (a UUID); it is
/// still checked to be a single plain file name.
fn staging_file(base: &Path, staging: &str) -> AppResult<PathBuf> {
    let valid =
        !staging.is_empty() && staging.len() <= 64 && staging.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !valid {
        return Err(AppError::InvalidInput("invalid staging name".into()));
    }
    Ok(base.join(WORK_DIR).join(STAGING_DIR).join(format!("{staging}.part")))
}

/// Path of an entry below a root with only its parent folder resolved, so that
/// a link in place of the file is seen as a link, not followed. `None` when
/// the parent folder does not exist.
fn entry_path(root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<Option<PathBuf>> {
    let base = canonical_root(root)?;
    let components: Vec<&str> = path.components().collect();
    let Some((name, folders)) = components.split_last() else {
        return Err(AppError::InvalidInput("empty path".into()));
    };
    let mut parent = base.clone();
    for component in folders {
        parent.push(component);
    }
    let parent = match dunce::canonicalize(&parent) {
        Ok(parent) => parent,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("cannot open the folder of '{}'", path.as_str()), err)),
    };
    if !parent.starts_with(&base) {
        return Err(AppError::Forbidden(format!(
            "'{}' points outside its folder",
            path.as_str()
        )));
    }
    Ok(Some(parent.join(name)))
}

/// Writes the identity marker atomically (temporary file, then rename).
fn write_marker(work: &Path, id: &str) -> AppResult<()> {
    let temp = work.join(format!(".{ROOT_ID_FILE}.{}.tmp", imgstow_domain::JobId::new()));
    std::fs::write(&temp, format!("{id}\n")).map_err(|e| io_err("cannot write the folder marker", e))?;
    std::fs::rename(&temp, work.join(ROOT_ID_FILE)).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        io_err("cannot write the folder marker", e)
    })?;
    sync_dir(work).map_err(|e| io_err("cannot flush folder", e))
}

/// Free bytes for unprivileged users on the volume of `dir`.
#[cfg(unix)]
fn free_bytes(dir: &Path) -> AppResult<Option<u64>> {
    let stat = rustix::fs::statvfs(dir)
        .map_err(|e| io_err(&format!("cannot read the free space of '{}'", dir.display()), e.into()))?;
    Ok(Some(stat.f_bavail.saturating_mul(stat.f_frsize)))
}

/// Free bytes for this user (quotas count) on the volume of `dir`. Some network
/// drives do not tell; that must not block writing to them, so it is unknown
/// then and the check is skipped.
#[cfg(windows)]
fn free_bytes(dir: &Path) -> AppResult<Option<u64>> {
    match fs4::available_space(dir) {
        Ok(free) => Ok(Some(free)),
        Err(e) => {
            tracing::warn!(dir = %dir.display(), error = %e, "the volume does not report its free space");
            Ok(None)
        }
    }
}

/// Flushes a folder's entries to disk (Unix; elsewhere the file system flushes
/// metadata with the file).
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

/// Creates the folders of `path` below `base` and verifies that the result is
/// a real folder inside the root (no symbolic link on the way).
fn confined_parent(base: &Path, path: &RelativeMediaPath) -> AppResult<PathBuf> {
    let mut parent = base.to_path_buf();
    let components: Vec<&str> = path.components().collect();
    for component in &components[..components.len().saturating_sub(1)] {
        let mut parts = Path::new(component).components();
        match (parts.next(), parts.next()) {
            (Some(Component::Normal(_)), None) => parent.push(component),
            _ => return Err(AppError::InvalidInput(format!("invalid path '{}'", path.as_str()))),
        }
        match std::fs::symlink_metadata(&parent) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(AppError::Conflict(format!(
                    "'{}' exists and is not a folder",
                    parent.strip_prefix(base).map(display).unwrap_or_default()
                )));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&parent).map_err(|e| io_err("cannot create folder", e))?;
                if let Some(up) = parent.parent() {
                    sync_dir(up).map_err(|e| io_err("cannot flush folder", e))?;
                }
            }
            Err(err) => return Err(io_err("cannot open folder", err)),
        }
    }
    let resolved = dunce::canonicalize(&parent).map_err(|e| io_err("cannot open folder", e))?;
    if resolved != parent {
        return Err(AppError::Forbidden(format!(
            "'{}' leads outside its folder",
            path.as_str()
        )));
    }
    Ok(parent)
}

fn file_name_of(path: &RelativeMediaPath) -> AppResult<&str> {
    let name = path.file_name();
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(_)), None) => Ok(name),
        _ => Err(AppError::InvalidInput(format!(
            "invalid file name in '{}'",
            path.as_str()
        ))),
    }
}

/// Copies `from` into a new file `to` (never replacing one), hashing the bytes
/// read, and flushes the copy to disk.
fn copy_new(from: &Path, to: &Path) -> std::io::Result<String> {
    use std::io::Write;
    let mut input = std::fs::File::open(from)?;
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    // Keep the original's modification time (capture time fallback, rescans).
    if let Ok(modified) = input.metadata().and_then(|m| m.modified()) {
        output.set_modified(modified)?;
    }
    output.sync_all()?;
    Ok(hex::encode(hasher.finalize()))
}

/// Moves `from` to `to` without replacing an existing file. A hard link fails
/// atomically when `to` exists; file systems without hard links (FAT, some
/// network shares) fall back to checking first and renaming, which is safe as
/// long as only imgstow writes to the managed folder.
fn move_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Ok(()) => std::fs::remove_file(from),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(err),
        Err(_) => {
            if std::fs::symlink_metadata(to).is_ok() {
                return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "target exists"));
            }
            std::fs::rename(from, to)
        }
    }
}

/// A folder for imported media must be empty: imgstow does not mix its files
/// with existing ones.
fn check_empty_folder(folder: &Path) -> AppResult<()> {
    if !folder.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a folder",
            folder.display()
        )));
    }
    let mut entries =
        std::fs::read_dir(folder).map_err(|e| io_err(&format!("folder '{}' cannot be read", folder.display()), e))?;
    if entries.next().is_some() {
        return Err(AppError::Conflict(
            "the folder for imported media must be empty; imgstow does not mix its files with existing ones".into(),
        ));
    }
    Ok(())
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
fn walk(
    base: &Path,
    filter: &imgstow_domain::ScanFilter,
    events: &Sender<ScanEvent>,
    cancel: &CancellationToken,
) -> AppResult<()> {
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
            if entry.is_hidden() || (entry.file_type().is_dir() && is_skipped_folder(&name)) {
                return false;
            }
            // Folders left out by the filter rules are not even read.
            !(entry.file_type().is_dir() && filter.excludes_folder(&display(entry.relative_path())))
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
        if !filter.accepts_file(&display(&relative)) {
            continue;
        }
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
                sidecar: find_sidecar(entry.path(), &path),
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

/// The XMP sidecar of a medium: `<name>.xmp` (darktable, digiKam) before
/// `<stem>.xmp` (Lightroom, Capture One), lower or upper case extension. Only a
/// regular file in the same folder counts; links are ignored like everywhere.
fn find_sidecar(file: &Path, relative: &RelativeMediaPath) -> Option<SidecarFile> {
    let name = file.file_name()?.to_str()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let folder = relative.parent();
    for base in [name, stem] {
        for ext in ["xmp", "XMP"] {
            let candidate = format!("{base}.{ext}");
            let Ok(meta) = std::fs::symlink_metadata(file.with_file_name(&candidate)) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let joined = if folder.is_empty() {
                candidate
            } else {
                format!("{folder}/{candidate}")
            };
            let path = RelativeMediaPath::new(joined).ok()?;
            return Some(SidecarFile {
                path,
                size_bytes: meta.len(),
                modified_at: meta.modified().ok().and_then(to_offset_datetime),
            });
        }
    }
    None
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

/// Prefix and suffix of an unfinished export folder.
const PARTIAL_EXPORT_PREFIX: &str = ".imgstow-export-";
const PARTIAL_EXPORT_SUFFIX: &str = ".partial";

fn is_partial_export(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(PARTIAL_EXPORT_PREFIX) && n.ends_with(PARTIAL_EXPORT_SUFFIX))
}

/// A single folder or file name: no separators, no `.`/`..`.
fn plain_name(name: &str) -> AppResult<&str> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(_)), None) if !name.contains(['/', '\\']) => Ok(name),
        _ => Err(AppError::InvalidInput(format!("invalid name '{name}'"))),
    }
}

/// Writes one export file below `base`; `Ok(Some(reason))` when it was skipped.
fn write_export_file(base: &Path, write: &ExportWrite) -> AppResult<Option<String>> {
    use std::io::Write;
    let rel = RelativeMediaPath::new(&write.rel)
        .map_err(|e| AppError::InvalidInput(format!("invalid export path '{}': {e}", write.rel)))?;
    let parent = confined_parent(base, &rel)?;
    let file = parent.join(file_name_of(&rel)?);
    let mut options = std::fs::OpenOptions::new();
    if write.append {
        options.append(true).create(true);
    } else {
        options.write(true).create_new(true);
    }
    match options.open(&file) {
        Ok(mut out) => {
            out.write_all(&write.bytes)
                .map_err(|e| io_err("cannot write export file", e))?;
            Ok(None)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(Some(
            "a file with this name was already written (names that differ only by case collide on this file system)"
                .into(),
        )),
        Err(err) => Err(io_err("cannot create export file", err)),
    }
}

/// Copies `from` to the new file `to` (full export). Reading problems are
/// `Ok(Err(reason))`: the copy is removed and the original skipped; writing
/// problems are errors and end the export.
fn copy_original(from: &Path, to: &Path, rel: &str) -> AppResult<Result<ExportFileSum, String>> {
    use std::io::Write;
    let mut input = match std::fs::File::open(from) {
        Ok(input) => input,
        Err(err) => return Ok(Err(format!("the original cannot be read ({err})"))),
    };
    let mut output = match std::fs::OpenOptions::new().write(true).create_new(true).open(to) {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Ok(Err(
                "a file with this name was already written (names that differ only by case collide on this file system)"
                    .into(),
            ));
        }
        Err(err) => return Err(io_err("cannot create the copy of an original", err)),
    };
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER];
    let mut size = 0u64;
    loop {
        let n = match input.read(&mut buffer) {
            Ok(n) => n,
            Err(err) => {
                drop(output);
                let _ = std::fs::remove_file(to);
                return Ok(Err(format!("the original cannot be read ({err})")));
            }
        };
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
        if let Err(err) = output.write_all(&buffer[..n]) {
            drop(output);
            let _ = std::fs::remove_file(to);
            return Err(io_err("cannot write the copy of an original", err));
        }
    }
    if let Ok(modified) = input.metadata().and_then(|m| m.modified()) {
        let _ = output.set_modified(modified);
    }
    Ok(Ok(ExportFileSum {
        path: rel.to_owned(),
        size,
        sha256: hex::encode(hasher.finalize()),
    }))
}

/// Every file below `dir`, flushed and hashed, sorted by relative path.
fn checksums(dir: &Path) -> AppResult<Vec<ExportFileSum>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| io_err("cannot read export folder", e))? {
            let entry = entry.map_err(|e| io_err("cannot read export folder", e))?;
            let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| io_err("cannot read export file", e))?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                // Write access: Windows refuses to flush a file opened read-only.
                std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(entry.path())
                    .and_then(|f| f.sync_all())
                    .map_err(|e| io_err("cannot flush export file", e))?;
                let rel = entry.path().strip_prefix(dir).map(display).unwrap_or_default();
                out.push(ExportFileSum {
                    path: rel,
                    size: meta.len(),
                    sha256: hash_file(&entry.path()).map_err(|e| io_err("cannot read export file", e))?,
                });
            }
        }
        sync_dir(&folder).map_err(|e| io_err("cannot flush export folder", e))?;
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Internal(format!("storage worker failed: {e}")))?
}

#[async_trait]
impl StorageProvider for FilesystemStorage {
    fn capabilities(&self, access: AccessMode) -> StorageCapabilities {
        // Managed folders take new files (import) and can delete their own
        // files on request (ADR 0028); referenced folders are never written.
        StorageCapabilities {
            version: CAPABILITIES_VERSION,
            read: true,
            write: access == AccessMode::ReadWrite,
            delete: access == AccessMode::ReadWrite,
            range_read: true,
            list: true,
            atomic_rename: access == AccessMode::ReadWrite,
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
            let canonical = dunce::canonicalize(&path)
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
            walk(&base, &root.scan_filter, &events, &cancel)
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

    async fn copy_into_export(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        dir: &Path,
        rel: &str,
    ) -> AppResult<Result<ExportFileSum, String>> {
        let (root, path, dir, rel) = (root.clone(), path.clone(), dir.to_path_buf(), rel.to_owned());
        blocking(move || {
            let from = match confined_file(&root, &path) {
                Ok(from) => from,
                Err(AppError::Forbidden(reason)) => return Ok(Err(reason)),
                Err(err) => return Ok(Err(format!("the original cannot be read ({err})"))),
            };
            let target = RelativeMediaPath::new(&rel)
                .map_err(|e| AppError::InvalidInput(format!("invalid export path '{rel}': {e}")))?;
            let parent = match confined_parent(&dir, &target) {
                Ok(parent) => parent,
                // A file where a folder is needed: names that differ only by case.
                Err(AppError::Conflict(reason)) => return Ok(Err(reason)),
                Err(err) => return Err(err),
            };
            let to = parent.join(file_name_of(&target)?);
            copy_original(&from, &to, &rel)
        })
        .await
    }

    async fn flush_export_file(&self, dir: &Path, rel: &str) -> AppResult<()> {
        let (dir, rel) = (dir.to_path_buf(), rel.to_owned());
        blocking(move || {
            let target = RelativeMediaPath::new(&rel)
                .map_err(|e| AppError::InvalidInput(format!("invalid export path '{rel}': {e}")))?;
            let parent = confined_parent(&dir, &target)?;
            let file = parent.join(file_name_of(&target)?);
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&file)
                .and_then(|f| f.sync_all())
                .map_err(|e| io_err("cannot flush export file", e))?;
            sync_dir(&parent).map_err(|e| io_err("cannot flush export folder", e))
        })
        .await
    }

    async fn read_export_file(&self, folder: &Path, name: &str, max_bytes: u64) -> AppResult<(Vec<u8>, String)> {
        let (folder, name) = (folder.to_path_buf(), name.to_owned());
        blocking(move || {
            let name = plain_name(&name)?;
            let file = folder.join(name);
            // A link could point anywhere; only plain files of the folder are read.
            let meta = match std::fs::symlink_metadata(&file) {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(AppError::NotFound(format!("the export has no {name}")));
                }
                Err(e) => return Err(io_err(&format!("cannot read {name}"), e)),
            };
            if !meta.is_file() {
                return Err(AppError::InvalidInput(format!("{name} of the export is not a file")));
            }
            let mut reader = std::fs::File::open(&file).map_err(|e| io_err(&format!("cannot open {name}"), e))?;
            let mut bytes = Vec::new();
            (&mut reader)
                .take(max_bytes + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| io_err(&format!("cannot read {name}"), e))?;
            if bytes.len() as u64 > max_bytes {
                return Err(AppError::InvalidInput(format!(
                    "{name} is larger than {max_bytes} bytes"
                )));
            }
            let sha256 = hex::encode(Sha256::digest(&bytes));
            Ok((bytes, sha256))
        })
        .await
    }

    async fn read_sidecar(&self, root: &StorageRoot, path: &RelativeMediaPath, max_bytes: u64) -> AppResult<Vec<u8>> {
        let root = root.clone();
        let path = path.clone();
        blocking(move || {
            let file = confined_file(&root, &path)?;
            let mut reader =
                std::fs::File::open(&file).map_err(|e| io_err(&format!("cannot open '{}'", path.as_str()), e))?;
            // Read one byte more than allowed to notice files that are too large,
            // also when they grow between a size check and the read.
            let mut bytes = Vec::new();
            (&mut reader)
                .take(max_bytes + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| io_err(&format!("cannot read '{}'", path.as_str()), e))?;
            if bytes.len() as u64 > max_bytes {
                return Err(AppError::InvalidInput(format!(
                    "'{}' is larger than {max_bytes} bytes",
                    path.as_str()
                )));
            }
            Ok(bytes)
        })
        .await
    }

    async fn write_sidecar(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        bytes: Vec<u8>,
    ) -> AppResult<SidecarFile> {
        let (root, path) = (root.clone(), path.clone());
        blocking(move || {
            let base = writable_root(&root)?;
            let Some(target) = entry_path(&root, &path)? else {
                return Err(AppError::NotFound(format!("the folder of '{}' is gone", path.as_str())));
            };
            match std::fs::symlink_metadata(&target) {
                Ok(meta) if !meta.is_file() => {
                    return Err(AppError::Forbidden(format!(
                        "'{}' is not a regular file; it is left as it is",
                        path.as_str()
                    )));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(io_err(&format!("cannot read '{}'", path.as_str()), err)),
            }
            let flushed = |temp: &Path| -> std::io::Result<()> {
                let mut file = std::fs::File::create_new(temp)?;
                std::io::Write::write_all(&mut file, &bytes)?;
                file.sync_all()
            };
            // The work area is on the same volume as the root; a folder mounted
            // below it is not, so the temporary file then goes next to the target.
            let staging = base.join(WORK_DIR).join(STAGING_DIR);
            let name = format!("{}.xmp.part", imgstow_domain::JobId::new());
            let mut temp = staging.join(&name);
            let written = std::fs::create_dir_all(&staging).and_then(|()| flushed(&temp));
            let renamed = written.and_then(|()| std::fs::rename(&temp, &target));
            if let Err(err) = renamed {
                let _ = std::fs::remove_file(&temp);
                if err.kind() != std::io::ErrorKind::CrossesDevices {
                    return Err(io_err(&format!("cannot write '{}'", path.as_str()), err));
                }
                temp = target.with_file_name(format!(".{name}"));
                flushed(&temp)
                    .and_then(|()| std::fs::rename(&temp, &target))
                    .map_err(|e| {
                        let _ = std::fs::remove_file(&temp);
                        io_err(&format!("cannot write '{}'", path.as_str()), e)
                    })?;
            }
            if let Some(parent) = target.parent() {
                let _ = sync_dir(parent);
            }
            let meta = std::fs::symlink_metadata(&target)
                .map_err(|e| io_err(&format!("cannot read '{}'", path.as_str()), e))?;
            Ok(SidecarFile {
                path,
                size_bytes: meta.len(),
                modified_at: meta.modified().ok().and_then(to_offset_datetime),
            })
        })
        .await
    }

    async fn managed_folder_candidate(&self, location: &str) -> AppResult<PathBuf> {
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
            let folder = match std::fs::symlink_metadata(&path) {
                Ok(_) => {
                    let canonical = dunce::canonicalize(&path)
                        .map_err(|e| io_err(&format!("folder '{}' cannot be opened", path.display()), e))?;
                    check_empty_folder(&canonical)?;
                    canonical
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                        return Err(AppError::InvalidInput(
                            "choose a folder inside an existing folder".into(),
                        ));
                    };
                    let mut parts = Path::new(name).components();
                    if !matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None)) {
                        return Err(AppError::InvalidInput("invalid folder name".into()));
                    }
                    let parent = dunce::canonicalize(parent)
                        .map_err(|e| io_err(&format!("folder '{}' cannot be opened", parent.display()), e))?;
                    if !parent.is_dir() {
                        return Err(AppError::InvalidInput(format!(
                            "'{}' is not a folder",
                            parent.display()
                        )));
                    }
                    parent.join(name)
                }
                Err(err) => return Err(io_err(&format!("folder '{}' cannot be opened", path.display()), err)),
            };
            if folder.parent().is_none() {
                return Err(AppError::InvalidInput(
                    "the root of a file system cannot be used; choose or create a folder".into(),
                ));
            }
            Ok(folder)
        })
        .await
    }

    async fn prepare_managed_folder(&self, folder: &Path, root: StorageRootId) -> AppResult<()> {
        let folder = folder.to_path_buf();
        blocking(move || {
            match std::fs::create_dir(&folder) {
                Ok(()) => {
                    if let Some(parent) = folder.parent() {
                        sync_dir(parent).map_err(|e| io_err("cannot flush folder", e))?;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => check_empty_folder(&folder)?,
                Err(err) => return Err(io_err(&format!("folder '{}' cannot be created", folder.display()), err)),
            }
            if dunce::canonicalize(&folder).map_err(|e| io_err("cannot open folder", e))? != folder {
                return Err(AppError::Conflict(
                    "the folder changed while it was being set up".into(),
                ));
            }
            let staging = folder.join(WORK_DIR).join(STAGING_DIR);
            std::fs::create_dir_all(&staging)
                .map_err(|e| io_err(&format!("folder '{}' is not writable", folder.display()), e))?;
            write_marker(&folder.join(WORK_DIR), &root.to_string())?;
            sync_dir(&folder).map_err(|e| io_err("cannot flush folder", e))?;
            Ok(())
        })
        .await
    }

    async fn root_marker(&self, root: &StorageRoot) -> AppResult<RootMarker> {
        let root = root.clone();
        blocking(move || {
            let work = canonical_root(&root)?.join(WORK_DIR);
            if !std::fs::symlink_metadata(&work).is_ok_and(|m| m.is_dir()) {
                return Ok(RootMarker::Missing);
            }
            let marker = work.join(ROOT_ID_FILE);
            match std::fs::symlink_metadata(&marker) {
                Ok(meta) if meta.is_file() && meta.len() <= 128 => {
                    let text =
                        std::fs::read_to_string(&marker).map_err(|e| io_err("cannot read the folder marker", e))?;
                    let id = text.trim();
                    Ok(if id == root.id.to_string() {
                        RootMarker::Matches
                    } else {
                        RootMarker::Other(id.chars().take(64).collect())
                    })
                }
                Ok(_) => Ok(RootMarker::Other("(not a marker file)".into())),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(RootMarker::Unmarked),
                Err(err) => Err(io_err("cannot read the folder marker", err)),
            }
        })
        .await
    }

    async fn delete_managed_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
    ) -> AppResult<FileDeletion> {
        if root.access_mode != AccessMode::ReadWrite {
            return Err(AppError::Forbidden(format!(
                "'{}' is a referenced folder; imgstow never deletes its files",
                root.display_name
            )));
        }
        let (root, path) = (root.clone(), path.clone());
        blocking(move || {
            let Some(file) = entry_path(&root, &path)? else {
                return Ok(FileDeletion::Gone);
            };
            let meta = match std::fs::symlink_metadata(&file) {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(FileDeletion::Gone),
                Err(err) => return Err(io_err(&format!("cannot read '{}'", path.as_str()), err)),
            };
            if !meta.is_file() {
                return Ok(FileDeletion::Changed);
            }
            let modified = meta.modified().ok().and_then(to_offset_datetime);
            if meta.len() != size_bytes || modified != modified_at {
                return Ok(FileDeletion::Changed);
            }
            std::fs::remove_file(&file).map_err(|e| io_err(&format!("cannot delete '{}'", path.as_str()), e))?;
            if let Some(parent) = file.parent() {
                let _ = sync_dir(parent);
            }
            Ok(FileDeletion::Deleted)
        })
        .await
    }

    async fn write_root_marker(&self, root: &StorageRoot) -> AppResult<()> {
        let root = root.clone();
        blocking(move || {
            let work = canonical_root(&root)?.join(WORK_DIR);
            if !std::fs::symlink_metadata(&work).is_ok_and(|m| m.is_dir()) {
                return Err(AppError::Unavailable(format!(
                    "'{}' has no work area; it is not set up as a managed folder",
                    root.display_name
                )));
            }
            write_marker(&work, &root.id.to_string())
        })
        .await
    }

    async fn stat_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
    ) -> AppResult<Option<(u64, Option<OffsetDateTime>)>> {
        let (root, path) = (root.clone(), path.clone());
        blocking(move || {
            let Some(file) = entry_path(&root, &path)? else {
                return Ok(None);
            };
            match std::fs::symlink_metadata(&file) {
                Ok(meta) if meta.is_file() => Ok(Some((meta.len(), meta.modified().ok().and_then(to_offset_datetime)))),
                Ok(_) => Ok(None),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(io_err(&format!("cannot read '{}'", path.as_str()), err)),
            }
        })
        .await
    }

    fn watch_root(
        &self,
        root: &StorageRoot,
        changed: tokio::sync::mpsc::UnboundedSender<StorageRootId>,
    ) -> AppResult<imgstow_application::ports::WatchHandle> {
        use notify::{EventKind, RecursiveMode, Watcher};
        let base = canonical_root(root)?;
        let id = root.id;
        let work_area = base.join(WORK_DIR);
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let relevant = match &event {
                // A lost event (queue overflow) may hide any change.
                Err(_) => true,
                Ok(event) => {
                    !matches!(event.kind, EventKind::Access(_))
                        && event.paths.iter().any(|p| !p.starts_with(&work_area))
                }
            };
            if relevant {
                let _ = changed.send(id);
            }
        })
        .map_err(|e| AppError::Unsupported(format!("'{}' cannot be watched: {e}", root.display_name)))?;
        watcher
            .watch(&base, RecursiveMode::Recursive)
            .map_err(|e| AppError::Unsupported(format!("'{}' cannot be watched: {e}", root.display_name)))?;
        Ok(Box::new(watcher))
    }

    async fn free_space(&self, dir: &Path) -> AppResult<Option<u64>> {
        let dir = dir.to_path_buf();
        blocking(move || free_bytes(&dir)).await
    }

    async fn detect_takeout(&self, folder: &Path) -> AppResult<imgstow_application::takeout::TakeoutSource> {
        let folder = folder.to_path_buf();
        blocking(move || Ok(imgstow_takeout::detect(&folder))).await
    }

    async fn extract_takeout(
        &self,
        parts: &[PathBuf],
        dest: &Path,
        limits: imgstow_application::takeout::ExtractLimits,
    ) -> AppResult<imgstow_application::takeout::ExtractReport> {
        let (parts, dest) = (parts.to_vec(), dest.to_path_buf());
        blocking(move || imgstow_takeout::archive::extract(&parts, &dest, limits)).await
    }

    async fn takeout_index(&self, root: &Path) -> AppResult<imgstow_application::takeout::TakeoutIndex> {
        let root = root.to_path_buf();
        blocking(move || imgstow_takeout::index(&root)).await
    }

    async fn probe_writable(&self, dir: &Path) -> AppResult<()> {
        let dir = dir.to_path_buf();
        blocking(move || {
            let probe = dir.join(format!("{PROBE_PREFIX}{}", imgstow_domain::JobId::new()));
            let result = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&probe)
                .and_then(|mut file| std::io::Write::write_all(&mut file, b"probe"));
            let _ = std::fs::remove_file(&probe);
            result.map_err(|e| io_err(&format!("'{}' is not writable", dir.display()), e))
        })
        .await
    }

    async fn stat(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<(u64, Option<OffsetDateTime>)> {
        let root = root.clone();
        let path = path.clone();
        blocking(move || {
            let file = confined_file(&root, &path)?;
            let meta = std::fs::metadata(&file).map_err(|e| io_err(&format!("cannot read '{}'", path.as_str()), e))?;
            Ok((meta.len(), meta.modified().ok().and_then(to_offset_datetime)))
        })
        .await
    }

    async fn exists(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<bool> {
        let root = root.clone();
        let path = path.clone();
        blocking(move || {
            let mut candidate = canonical_root(&root)?;
            for component in path.components() {
                candidate.push(component);
            }
            if std::fs::symlink_metadata(&candidate).is_ok() {
                return Ok(true);
            }
            // Names that differ only by letter case or Unicode form collide on
            // Windows and macOS, and when the folder is moved there later.
            let Some(folder) = candidate.parent() else {
                return Ok(false);
            };
            let entries = match std::fs::read_dir(folder) {
                Ok(entries) => entries,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(err) => return Err(io_err("cannot read folder", err)),
            };
            let wanted = path.collision_key();
            let parent = path.parent();
            for entry in entries {
                let entry = entry.map_err(|e| io_err("cannot read folder", e))?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let sibling = if parent.is_empty() {
                    name
                } else {
                    format!("{parent}/{name}")
                };
                if RelativeMediaPath::new(sibling).is_ok_and(|p| p.collision_key() == wanted) {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
    }

    async fn stage_copy(
        &self,
        source: &StorageRoot,
        path: &RelativeMediaPath,
        target: &StorageRoot,
        staging: &str,
    ) -> AppResult<String> {
        let (source, target, path, staging) = (source.clone(), target.clone(), path.clone(), staging.to_owned());
        blocking(move || {
            let from = confined_file(&source, &path)?;
            let base = writable_root(&target)?;
            let to = staging_file(&base, &staging)?;
            // The work area must exist already: creating it here would write into
            // an empty mount point when the drive is not connected (ADR 0027).
            if !std::fs::symlink_metadata(base.join(WORK_DIR)).is_ok_and(|m| m.is_dir()) {
                return Err(AppError::Unavailable(format!(
                    "'{}' has no work area; is the drive connected?",
                    target.display_name
                )));
            }
            std::fs::create_dir_all(to.parent().unwrap_or(&base))
                .map_err(|e| io_err("cannot create the staging folder", e))?;
            match copy_new(&from, &to) {
                Ok(sha) => Ok(sha),
                Err(err) => {
                    // A partial copy is useless; the journal still says "planned".
                    let _ = std::fs::remove_file(&to);
                    Err(io_err(&format!("cannot copy '{}'", path.as_str()), err))
                }
            }
        })
        .await
    }

    async fn stage_file(&self, file: &Path, target: &StorageRoot, staging: &str) -> AppResult<String> {
        let (from, target, staging) = (file.to_path_buf(), target.clone(), staging.to_owned());
        blocking(move || {
            let base = writable_root(&target)?;
            let to = staging_file(&base, &staging)?;
            // As in `stage_copy`: never create the work area of a drive that is
            // not connected.
            if !std::fs::symlink_metadata(base.join(WORK_DIR)).is_ok_and(|m| m.is_dir()) {
                return Err(AppError::Unavailable(format!(
                    "'{}' has no work area; is the drive connected?",
                    target.display_name
                )));
            }
            std::fs::create_dir_all(to.parent().unwrap_or(&base))
                .map_err(|e| io_err("cannot create the staging folder", e))?;
            match copy_new(&from, &to) {
                Ok(sha) => Ok(sha),
                Err(err) => {
                    let _ = std::fs::remove_file(&to);
                    Err(io_err("cannot copy the downloaded file", err))
                }
            }
        })
        .await
    }

    async fn staged_sha256(&self, target: &StorageRoot, staging: &str) -> AppResult<Option<String>> {
        let (target, staging) = (target.clone(), staging.to_owned());
        blocking(move || {
            let base = writable_root(&target)?;
            let file = staging_file(&base, &staging)?;
            match hash_file(&file) {
                Ok(sha) => Ok(Some(sha)),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(io_err("cannot read the staged copy", err)),
            }
        })
        .await
    }

    async fn publish_staged(&self, target: &StorageRoot, staging: &str, path: &RelativeMediaPath) -> AppResult<()> {
        let (target, staging, path) = (target.clone(), staging.to_owned(), path.clone());
        blocking(move || {
            let base = writable_root(&target)?;
            let from = staging_file(&base, &staging)?;
            let parent = confined_parent(&base, &path)?;
            let to = parent.join(file_name_of(&path)?);
            move_no_replace(&from, &to).map_err(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    AppError::Conflict(format!("'{}' already exists", path.as_str()))
                } else {
                    io_err(&format!("cannot place '{}'", path.as_str()), err)
                }
            })?;
            sync_dir(&parent).map_err(|e| io_err("cannot flush folder", e))?;
            if let Some(dir) = from.parent() {
                sync_dir(dir).map_err(|e| io_err("cannot flush folder", e))?;
            }
            Ok(())
        })
        .await
    }

    async fn discard_staged(&self, target: &StorageRoot, staging: &str) -> AppResult<()> {
        let (target, staging) = (target.clone(), staging.to_owned());
        blocking(move || {
            let base = writable_root(&target)?;
            let file = staging_file(&base, &staging)?;
            match std::fs::remove_file(&file) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(io_err("cannot remove the staged copy", err)),
            }
        })
        .await
    }

    async fn create_export_dir(&self, parent: &Path, name: &str) -> AppResult<PathBuf> {
        let (parent, name) = (parent.to_path_buf(), name.to_owned());
        blocking(move || {
            let name = plain_name(&name)?;
            let resolved = dunce::canonicalize(&parent).map_err(|e| io_err("cannot open the export folder", e))?;
            if resolved != parent || !resolved.is_dir() {
                return Err(AppError::Forbidden("the export folder moved or is not a folder".into()));
            }
            let dir = parent.join(name);
            std::fs::create_dir(&dir).map_err(|e| io_err("cannot create the export folder", e))?;
            sync_dir(&parent).map_err(|e| io_err("cannot flush folder", e))?;
            Ok(dir)
        })
        .await
    }

    async fn write_export_files(&self, dir: &Path, files: Vec<ExportWrite>) -> AppResult<Vec<Option<String>>> {
        let dir = dir.to_path_buf();
        blocking(move || files.iter().map(|w| write_export_file(&dir, w)).collect()).await
    }

    async fn export_checksums(&self, dir: &Path) -> AppResult<Vec<ExportFileSum>> {
        let dir = dir.to_path_buf();
        blocking(move || checksums(&dir)).await
    }

    async fn finish_export_dir(&self, dir: &Path, name: &str) -> AppResult<String> {
        let (dir, name) = (dir.to_path_buf(), name.to_owned());
        blocking(move || {
            let name = plain_name(&name)?.to_owned();
            let parent = dir
                .parent()
                .ok_or_else(|| AppError::internal("export folder without parent"))?
                .to_path_buf();
            for n in 1..1000u32 {
                let candidate = if n == 1 { name.clone() } else { format!("{name}-{n}") };
                let target = parent.join(&candidate);
                if std::fs::symlink_metadata(&target).is_ok() {
                    continue;
                }
                std::fs::rename(&dir, &target).map_err(|e| io_err("cannot finish the export folder", e))?;
                sync_dir(&parent).map_err(|e| io_err("cannot flush folder", e))?;
                return Ok(candidate);
            }
            Err(AppError::Conflict(format!(
                "no free name for the export folder '{name}'"
            )))
        })
        .await
    }

    async fn remove_partial_export(&self, dir: &Path) -> AppResult<()> {
        let dir = dir.to_path_buf();
        blocking(move || {
            if !is_partial_export(&dir) {
                return Err(AppError::Forbidden(format!(
                    "'{}' is not an unfinished export folder",
                    dir.display()
                )));
            }
            match std::fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() => {
                    std::fs::remove_dir_all(&dir).map_err(|e| io_err("cannot remove the unfinished export", e))
                }
                Ok(_) => Err(AppError::Forbidden(format!("'{}' is not a folder", dir.display()))),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(io_err("cannot open the unfinished export", err)),
            }
        })
        .await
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
