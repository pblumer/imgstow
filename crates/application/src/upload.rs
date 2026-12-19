//! Browser upload into a managed folder (IMP-01, ADR 0030).
//!
//! Uploaded files are staged in imgstow's own data folder, one folder per
//! upload: `<upload_dir>/<id>/session.json` and `<upload_dir>/<id>/files/`.
//! The staged files then go through the ordinary import: plan (duplicates,
//! preview), copy with verification, catalog. The staging folder is removed
//! once its import is finished or discarded, or after a day without import.

use std::path::{Path, PathBuf};

use imgstow_domain::{ImportId, LibraryId, MediaFormat, StorageRootId, UploadId};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;

use crate::model::{Import, ImportLayout, ImportStatus};
use crate::service::App;
use crate::{AppError, AppResult};

/// The largest single file accepted (camera videos can be large).
pub const MAX_UPLOAD_FILE_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Free space left on the data volume after a file.
const FREE_SPACE_RESERVE: u64 = 512 * 1024 * 1024;
/// An upload without import is removed after this long.
const ABANDONED_AFTER: time::Duration = time::Duration::hours(24);

/// A browser upload: files staged for an import into a managed folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Upload {
    pub id: UploadId,
    pub library_id: LibraryId,
    pub target_root_id: StorageRootId,
    /// The import of the staged files, once started.
    pub import_id: Option<ImportId>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A file stored in an upload, under the name it got (made unique).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UploadedFile {
    pub name: String,
    pub size_bytes: u64,
}

/// Writes one uploaded file: chunks go to a temporary file that becomes the
/// file only on `finish`; dropped unfinished, the temporary file is removed.
pub struct UploadWriter {
    file: Option<tokio::fs::File>,
    part: PathBuf,
    dir: PathBuf,
    name: String,
    written: u64,
    limit: u64,
}

impl UploadWriter {
    pub async fn write(&mut self, chunk: &[u8]) -> AppResult<()> {
        self.written += chunk.len() as u64;
        if self.written > self.limit {
            return Err(AppError::InvalidInput(format!(
                "'{}' is larger than allowed or announced",
                self.name
            )));
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| AppError::internal("upload already finished"))?;
        file.write_all(chunk)
            .await
            .map_err(|e| io_error("cannot write the upload", &e))
    }

    /// Completes the file under a name not yet taken in this upload.
    pub async fn finish(mut self) -> AppResult<UploadedFile> {
        let Some(mut file) = self.file.take() else {
            return Err(AppError::internal("upload already finished"));
        };
        file.flush()
            .await
            .map_err(|e| io_error("cannot write the upload", &e))?;
        file.sync_all()
            .await
            .map_err(|e| io_error("cannot write the upload", &e))?;
        drop(file);
        if self.written == 0 {
            return Err(AppError::InvalidInput(format!("'{}' is empty", self.name)));
        }
        let (part, dir, name) = (self.part.clone(), self.dir.clone(), self.name.clone());
        let stored = tokio::task::spawn_blocking(move || -> AppResult<String> {
            // hard_link fails when the name exists: no file is ever replaced.
            for n in 1..=999u32 {
                let candidate = numbered(&name, n);
                match std::fs::hard_link(&part, dir.join(&candidate)) {
                    Ok(()) => {
                        let _ = std::fs::remove_file(&part);
                        return Ok(candidate);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(err) => return Err(io_error("cannot store the upload", &err)),
                }
            }
            Err(AppError::Conflict(format!("too many files named '{name}'")))
        })
        .await
        .map_err(|e| AppError::internal(format!("upload task failed: {e}")))??;
        Ok(UploadedFile {
            name: stored,
            size_bytes: self.written,
        })
    }
}

impl Drop for UploadWriter {
    fn drop(&mut self) {
        if self.file.is_some() || self.part.exists() {
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

/// `name`, then `stem (2).ext`, `stem (3).ext`, ...
fn numbered(name: &str, n: u32) -> String {
    if n == 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

fn io_error(what: &str, err: &std::io::Error) -> AppError {
    AppError::Unavailable(format!("{what}: {err}"))
}

/// A file name from the browser: one plain name of a supported media file.
fn checked_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    let plain = !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control());
    if !plain {
        return Err(AppError::InvalidInput(format!("'{name}' is not a valid file name")));
    }
    if MediaFormat::from_file_name(name).is_none() {
        return Err(AppError::Unsupported(format!(
            "'{name}' is not a photo or video format imgstow imports"
        )));
    }
    Ok(name.to_owned())
}

impl App {
    fn upload_root(&self) -> AppResult<&Path> {
        self.inner
            .config
            .upload_dir
            .as_deref()
            .ok_or_else(|| AppError::Unsupported("uploads are not available here".into()))
    }

    fn upload_dir(&self, id: UploadId) -> AppResult<PathBuf> {
        Ok(self.upload_root()?.join(id.to_string()))
    }

    /// Starts an upload into a managed folder of the library.
    pub async fn create_upload(&self, library: LibraryId, target: StorageRootId) -> AppResult<Upload> {
        self.require_library(library).await?;
        self.managed_root(library, target).await?;
        let upload = Upload {
            id: UploadId::new(),
            library_id: library,
            target_root_id: target,
            import_id: None,
            created_at: OffsetDateTime::now_utc(),
        };
        let dir = self.upload_dir(upload.id)?;
        tokio::fs::create_dir_all(dir.join("files"))
            .await
            .map_err(|e| io_error("cannot prepare the upload folder", &e))?;
        write_session(&dir, &upload).await?;
        Ok(upload)
    }

    pub async fn get_upload(&self, id: UploadId) -> AppResult<Upload> {
        let dir = self.upload_dir(id)?;
        let raw = match tokio::fs::read(dir.join("session.json")).await {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(AppError::NotFound(format!("upload {id}")));
            }
            Err(err) => return Err(io_error("cannot read the upload", &err)),
        };
        serde_json::from_slice(&raw).map_err(|e| AppError::internal(format!("upload {id} is damaged: {e}")))
    }

    /// Opens a file of an upload for writing. `announced` is the size the
    /// client gave (Content-Length), checked against the free space.
    pub async fn upload_file(&self, id: UploadId, name: &str, announced: Option<u64>) -> AppResult<UploadWriter> {
        let upload = self.get_upload(id).await?;
        if upload.import_id.is_some() {
            return Err(AppError::Conflict("the upload has been handed to its import".into()));
        }
        let name = checked_name(name)?;
        let limit = announced.unwrap_or(MAX_UPLOAD_FILE_BYTES);
        if limit > MAX_UPLOAD_FILE_BYTES {
            return Err(AppError::InvalidInput(format!("'{name}' is larger than allowed")));
        }
        let dir = self.upload_dir(id)?.join("files");
        let needed = announced.unwrap_or(0).saturating_add(FREE_SPACE_RESERVE);
        if let Some(free) = self.inner.storage.free_space(&dir).await?
            && free < needed
        {
            return Err(AppError::Conflict(format!(
                "not enough free space for '{name}' in imgstow's data folder: {} MB needed, {} MB free",
                needed.div_ceil(1024 * 1024),
                free / (1024 * 1024)
            )));
        }
        let part = dir.join(format!(".{}.part", uuid::Uuid::now_v7()));
        let file = tokio::fs::File::create_new(&part)
            .await
            .map_err(|e| io_error("cannot write the upload", &e))?;
        Ok(UploadWriter {
            file: Some(file),
            part,
            dir,
            name,
            written: 0,
            limit,
        })
    }

    /// Plans the import of the uploaded files (the usual preview follows).
    pub async fn import_upload(&self, id: UploadId, layout: ImportLayout) -> AppResult<Import> {
        let mut upload = self.get_upload(id).await?;
        if let Some(existing) = upload.import_id {
            return self.get_import(existing).await;
        }
        let target = self.managed_root(upload.library_id, upload.target_root_id).await?;
        let dir = self.upload_dir(id)?;
        let files = self
            .inner
            .storage
            .resolve_folder(&dir.join("files").to_string_lossy())
            .await?;
        let import = self.plan_import_from(upload.library_id, &files, target, layout).await?;
        upload.import_id = Some(import.id);
        write_session(&dir, &upload).await?;
        Ok(import)
    }

    /// Removes an upload that has no import in progress.
    pub async fn discard_upload(&self, id: UploadId) -> AppResult<()> {
        let upload = self.get_upload(id).await?;
        if let Some(import) = upload.import_id {
            let import = self.get_import(import).await?;
            if !matches!(
                import.status,
                ImportStatus::Finished | ImportStatus::Discarded | ImportStatus::Failed
            ) {
                return Err(AppError::Conflict(
                    "its import is still open; discard the import first".into(),
                ));
            }
        }
        let dir = self.upload_dir(id)?;
        tokio::fs::remove_dir_all(&dir)
            .await
            .map_err(|e| io_error("cannot remove the upload", &e))
    }

    /// Removes uploads whose import is over, and uploads never imported after
    /// a day. Only folders of imgstow's own upload folder are touched.
    pub async fn clean_uploads(&self, now: OffsetDateTime) -> AppResult<u64> {
        let Ok(root) = self.upload_root() else { return Ok(0) };
        let mut entries = match tokio::fs::read_dir(root).await {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(err) => return Err(io_error("cannot read the upload folder", &err)),
        };
        let mut removed = 0;
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|e| io_error("cannot read the upload folder", &e))?
        {
            let Some(id) = entry.file_name().to_str().and_then(|n| n.parse::<UploadId>().ok()) else {
                continue;
            };
            let over = match self.get_upload(id).await {
                Ok(upload) => match upload.import_id {
                    Some(import) => match self.inner.catalog.get_import(import).await? {
                        Some(import) => matches!(
                            import.status,
                            ImportStatus::Finished | ImportStatus::Discarded | ImportStatus::Failed
                        ),
                        None => true,
                    },
                    None => now - upload.created_at > ABANDONED_AFTER,
                },
                // A folder without a readable session is left from a crash
                // while it was created.
                Err(_) => true,
            };
            if over && tokio::fs::remove_dir_all(entry.path()).await.is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

async fn write_session(dir: &Path, upload: &Upload) -> AppResult<()> {
    let raw = serde_json::to_vec_pretty(upload).map_err(|e| AppError::internal(e.to_string()))?;
    let tmp = dir.join("session.json.tmp");
    tokio::fs::write(&tmp, raw)
        .await
        .map_err(|e| io_error("cannot write the upload", &e))?;
    tokio::fs::rename(&tmp, dir.join("session.json"))
        .await
        .map_err(|e| io_error("cannot write the upload", &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_media_file_names() {
        assert_eq!(checked_name(" IMG_0001.JPG ").unwrap(), "IMG_0001.JPG");
        for bad in ["", ".hidden.jpg", "a/b.jpg", "..\\b.jpg", "c:x.jpg", "x\u{0}.jpg"] {
            assert!(checked_name(bad).is_err(), "{bad:?}");
        }
        assert!(matches!(checked_name("notes.txt"), Err(AppError::Unsupported(_))));
    }

    #[test]
    fn taken_names_get_a_number() {
        assert_eq!(numbered("a.jpg", 1), "a.jpg");
        assert_eq!(numbered("a.jpg", 2), "a (2).jpg");
        assert_eq!(numbered("archive.tar.gz", 3), "archive.tar (3).gz");
        assert_eq!(numbered("noext", 2), "noext (2)");
    }
}
