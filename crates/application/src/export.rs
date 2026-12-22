//! Metadata-only export (LIB-04.4) with XMP sidecars kept in imgstow's own
//! area (LIB-04.2; ADR 0018). An export is a new folder with documented,
//! versioned files (format `imgstow.export` version 1, see
//! `docs/formats/export-v1.md`):
//!
//! - `manifest.json`: format, library, counts, roots and the size and SHA-256
//!   of every other file (read back from disk);
//! - `assets.jsonl`: one medium per line (capture time, technical data,
//!   rating, favourite, flag, tags, albums, every file with its checksum);
//! - `assets.csv`: one row per file, for spreadsheets;
//! - `albums.json`, `smart_albums.json`;
//! - `xmp/<folder>/<relative path>.xmp`: one standard XMP sidecar per file.
//!
//! Originals and existing sidecars are never written: the sidecars exist only
//! in the export. The folder is written under a hidden `.partial` name and
//! renamed when complete; an interrupted export is removed at the next start.

use crate::error::{AppError, AppResult};
use crate::model::{
    Album, AlbumKind, Export, ExportAssetRow, ExportStatus, IssueSeverity, Job, JobKind, JobProgress, StorageRoot,
};
use crate::ports::{ExportFileSum, ExportWrite};
use crate::service::App;
use imgstow_domain::{
    AccessMode, AlbumId, AssetId, CaptureTimeSource, ExportId, Flag, JobId, JobStatus, LibraryId, MediaFormat,
    MediaKind, Presence, RelativeMediaPath, StorageRootId,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::macros::format_description;
use tokio_util::sync::CancellationToken;

pub const EXPORT_FORMAT: &str = "imgstow.export";
pub const EXPORT_FORMAT_VERSION: u32 = 1;
/// Namespace of imgstow's own XMP properties (flag, favourite, albums, ids).
pub const XMP_NAMESPACE: &str = "urn:imgstow:xmp:1.0/";
/// Media read and written per step.
const PAGE: u32 = 500;
/// Exports listed per library.
const LIST_LIMIT: u32 = 20;

// ----- format version 1 ----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportManifest {
    pub format: String,
    pub format_version: u32,
    /// `metadata`: no originals are included.
    pub kind: String,
    pub generator: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub library: ExportLibrary,
    pub include_trashed: bool,
    pub counts: ExportCounts,
    pub roots: Vec<ExportRoot>,
    /// Every other file of the export (not this manifest), sorted by path.
    pub files: Vec<ExportFileSum>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportLibrary {
    pub id: LibraryId,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportCounts {
    pub assets: u64,
    pub locations: u64,
    pub albums: u64,
    pub smart_albums: u64,
    pub sidecars: u64,
    /// Sidecars not written (see the job's issues).
    pub sidecars_skipped: u64,
    /// Originals copied (full export).
    #[serde(default)]
    pub originals: u64,
    /// Originals not copied (see the job's issues).
    #[serde(default)]
    pub originals_skipped: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRoot {
    pub id: StorageRootId,
    pub display_name: String,
    /// Absolute path of the folder on the exporting machine.
    pub location: String,
    pub access_mode: AccessMode,
    /// Folder below `xmp/` holding the sidecars of this root.
    pub sidecar_folder: String,
}

/// One line of `assets.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportAssetRecord {
    pub id: AssetId,
    pub kind: MediaKind,
    pub format: MediaFormat,
    pub capture: ExportCapture,
    /// Stored (sensor) dimensions; `orientation` is the EXIF value (1-8).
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
    /// Tag paths with `/` between levels, sorted.
    pub tags: Vec<String>,
    /// Albums containing the medium (ids from `albums.json`).
    pub albums: Vec<AlbumId>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub trashed_at: Option<OffsetDateTime>,
    pub revision: u64,
    pub locations: Vec<ExportLocationRecord>,
    /// Edited variants with the recipe in effect (not their history). Absent
    /// in exports written before 0.1.0-beta.0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<ExportEditRecord>,
}

/// One edited variant of a medium.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportEditRecord {
    pub name: String,
    /// The recipe as the edit API takes it (`version` first). Kept as JSON
    /// here: a recipe of a newer imgstow is left out when the export is
    /// applied, instead of making the whole line unreadable.
    pub recipe: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportCapture {
    /// Local wall-clock time `YYYY-MM-DDTHH:MM:SS`.
    pub local: String,
    /// UTC offset `+HH:MM`, if known.
    pub offset: Option<String>,
    pub source: CaptureTimeSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportLocationRecord {
    pub root_id: StorageRootId,
    pub relative_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub presence: Presence,
    /// Path of the XMP sidecar in this export, if written.
    pub sidecar: Option<String>,
    /// Path of the copy of the original in this export (full export only).
    #[serde(default)]
    pub original: Option<String>,
}

/// One entry of `albums.json` (folders first-level order as in the catalog).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportAlbumRecord {
    pub id: AlbumId,
    pub parent_id: Option<AlbumId>,
    pub kind: AlbumKind,
    pub name: String,
    /// Names from the top level down, joined with `/`.
    pub path: String,
    /// Albums: the exported media in the album's manual order (since 2026-12-19;
    /// absent in older exports and for folders).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<AssetId>,
    /// Albums: the medium chosen as cover, when one was chosen and exported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_id: Option<AssetId>,
}

// ----- API -------------------------------------------------------------------------

impl App {
    pub async fn list_exports(&self, library: LibraryId) -> AppResult<Vec<Export>> {
        self.require_library(library).await?;
        self.inner.catalog.list_exports(library, LIST_LIMIT).await
    }

    pub async fn get_export(&self, id: ExportId) -> AppResult<Export> {
        self.inner
            .catalog
            .get_export(id)
            .await?
            .ok_or_else(|| AppError::NotFound("export not found".into()))
    }

    /// The folder an export is written into: existing, within the allowed
    /// folders and not inside a folder of any library (those are never
    /// written, ADR 0004).
    pub(crate) async fn export_parent(&self, parent: &str) -> AppResult<(PathBuf, String)> {
        let parent = self.inner.storage.resolve_folder(parent).await?;
        self.check_folder_policy(&parent)?;
        for other in self.inner.catalog.list_libraries().await? {
            for root in self.inner.catalog.list_storage_roots(other.id).await? {
                if root.provider == crate::model::ProviderKind::Filesystem
                    && parent.starts_with(Path::new(&root.location))
                {
                    return Err(AppError::InvalidInput(format!(
                        "exports are not written into a library folder ('{}'); choose a folder outside it",
                        root.display_name
                    )));
                }
            }
        }
        let parent_str = parent
            .to_str()
            .ok_or_else(|| AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into()))?
            .to_owned();
        Ok((parent, parent_str))
    }

    /// Starts a metadata export of the library into a new folder inside
    /// `parent`. The folder must exist, lie within the allowed folders and not
    /// inside a folder of any library (those are never written, ADR 0004).
    pub async fn start_export(
        &self,
        library: LibraryId,
        parent: &str,
        include_trashed: bool,
        include_originals: bool,
    ) -> AppResult<Export> {
        let lib = self.require_library(library).await?;
        let (parent, parent_str) = self.export_parent(parent).await?;
        let running = self.inner.catalog.exports_with_status(ExportStatus::Running).await?;
        if running.iter().any(|e| e.library_id == library) {
            return Err(AppError::Conflict(
                "an export of this library is already running".into(),
            ));
        }
        // Writable, and room for the originals of a full export (ADR 0027).
        self.inner.storage.probe_writable(&parent).await?;
        let needed = if include_originals {
            self.inner.catalog.original_bytes(library, include_trashed).await?
        } else {
            0
        };
        if let Some(free) = self.inner.storage.free_space(&parent).await? {
            let wanted = needed.saturating_add(crate::import::FREE_SPACE_RESERVE);
            if free < wanted {
                const MB: u64 = 1024 * 1024;
                return Err(AppError::Conflict(format!(
                    "not enough free space for the export: {} MB needed (including a reserve of {} MB), {} MB free",
                    wanted.div_ceil(MB),
                    crate::import::FREE_SPACE_RESERVE / MB,
                    free / MB
                )));
            }
        }
        let id = ExportId::new();
        let partial = format!(".imgstow-export-{id}.partial");
        let dir = self.inner.storage.create_export_dir(&parent, &partial).await?;
        let now = OffsetDateTime::now_utc();
        let job = Job {
            id: JobId::new(),
            kind: JobKind::Export,
            library_id: library,
            storage_root_id: None,
            status: JobStatus::Running,
            discovered: 0,
            processed: 0,
            added: 0,
            updated: 0,
            unchanged: 0,
            missing: 0,
            error_count: 0,
            warning_count: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        self.inner.catalog.create_job(&job).await?;
        let export = Export {
            id,
            library_id: library,
            job_id: job.id,
            kind: crate::model::ExportKind::Metadata,
            parent: parent_str,
            folder: partial,
            status: ExportStatus::Running,
            include_trashed,
            include_originals,
            assets: 0,
            files: 0,
            bytes: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        if let Err(err) = self.inner.catalog.insert_export(&export).await {
            let _ = self.inner.storage.remove_partial_export(&dir).await;
            return Err(err);
        }
        self.inner
            .catalog
            .append_audit(
                "export.start",
                &id.to_string(),
                json!({
                    "library": library.to_string(),
                    "include_trashed": include_trashed,
                    "include_originals": include_originals,
                }),
            )
            .await?;
        self.publish_job(job.id).await;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let started = export.clone();
        // Local time in the name, as the user sees it on the clock.
        let final_name = format!(
            "imgstow-export-{}-{}",
            safe_name(&lib.name, "library"),
            crate::localtime::to_local(now)
                .format(format_description!("[year]-[month]-[day]-[hour][minute][second]"))
                .unwrap_or_default()
        );
        tokio::spawn(async move {
            app.run_export(started, dir, final_name, cancel).await;
            app.unregister_job(job.id);
        });
        Ok(export)
    }

    async fn run_export(&self, mut export: Export, dir: PathBuf, name: String, cancel: CancellationToken) {
        let mut progress = JobProgress::default();
        let outcome = self.write_export(&mut export, &dir, &mut progress, &cancel).await;
        self.finish_export(export, &dir, &name, outcome, &cancel, progress)
            .await;
    }

    /// Records the end of an export: a complete folder gets its final name,
    /// anything else is removed.
    pub(crate) async fn finish_export(
        &self,
        mut export: Export,
        dir: &Path,
        name: &str,
        outcome: AppResult<()>,
        cancel: &CancellationToken,
        progress: JobProgress,
    ) {
        let catalog = &self.inner.catalog;
        let (status, job_status, message) = match outcome {
            Ok(()) if cancel.is_cancelled() => (
                ExportStatus::Cancelled,
                JobStatus::Cancelled,
                "the export was cancelled; nothing was kept".to_owned(),
            ),
            Ok(()) => match self.inner.storage.finish_export_dir(dir, name).await {
                Ok(folder) => {
                    export.folder = folder;
                    let status = if progress.warning_count > 0 || progress.error_count > 0 {
                        JobStatus::CompletedWithErrors
                    } else {
                        JobStatus::Succeeded
                    };
                    let path = Path::new(&export.parent).join(&export.folder);
                    (ExportStatus::Finished, status, format!("written to {}", path.display()))
                }
                Err(err) => (
                    ExportStatus::Failed,
                    JobStatus::Failed,
                    format!("the export failed ({err})"),
                ),
            },
            Err(err) => (
                ExportStatus::Failed,
                JobStatus::Failed,
                format!("the export failed ({err})"),
            ),
        };
        if status != ExportStatus::Finished {
            if let Err(err) = self.inner.storage.remove_partial_export(dir).await {
                tracing::error!(error = %err, "cannot remove an unfinished export");
            }
            export.files = 0;
            export.bytes = 0;
        }
        export.status = status;
        export.message = Some(message.clone());
        if let Err(err) = catalog.update_export(&export).await {
            tracing::error!(error = %err, "cannot record the export result");
        }
        let _ = catalog
            .finish_job(export.job_id, job_status, &progress, Some(&message))
            .await;
        self.publish_job(export.job_id).await;
    }

    async fn write_export(
        &self,
        export: &mut Export,
        dir: &Path,
        progress: &mut JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let catalog = &self.inner.catalog;
        let storage = &self.inner.storage;
        let library = catalog
            .get_library(export.library_id)
            .await?
            .ok_or_else(|| AppError::NotFound("library not found".into()))?;
        let root_list = catalog.list_storage_roots(export.library_id).await?;
        let storage_roots: HashMap<StorageRootId, StorageRoot> = root_list.iter().map(|r| (r.id, r.clone())).collect();
        let roots = export_roots(&root_list);
        // SHA-256 of every copied original as read, checked against the copy
        // read back from disk at the end.
        let mut copied: HashMap<String, String> = HashMap::new();
        let sidecar_folder: HashMap<StorageRootId, String> =
            roots.iter().map(|r| (r.id, r.sidecar_folder.clone())).collect();
        let albums = catalog.list_albums(export.library_id).await?;
        let album_paths = album_paths(&albums);
        let smart = catalog.list_smart_albums(export.library_id).await?;
        progress.discovered = catalog
            .count_export_assets(export.library_id, export.include_trashed)
            .await?;
        catalog.update_job_progress(export.job_id, progress).await?;
        self.publish_job(export.job_id).await;

        let mut counts = ExportCounts {
            albums: albums.len() as u64,
            smart_albums: smart.len() as u64,
            ..ExportCounts::default()
        };
        storage
            .write_export_files(
                dir,
                vec![
                    ExportWrite {
                        rel: "assets.jsonl".into(),
                        bytes: Vec::new(),
                        append: false,
                    },
                    ExportWrite {
                        rel: "assets.csv".into(),
                        bytes: csv_header().into_bytes(),
                        append: false,
                    },
                ],
            )
            .await?;
        let mut after = None;
        loop {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let rows = catalog
                .export_assets(export.library_id, export.include_trashed, after, PAGE)
                .await?;
            let Some(last) = rows.last() else { break };
            after = Some(last.id);
            let mut records: Vec<ExportAssetRecord> = rows.into_iter().map(record).collect();
            // Edits of this page (LIB-04.4): the recipe of each edited variant.
            let ids: Vec<AssetId> = records.iter().map(|r| r.id).collect();
            for variant in catalog.edited_variants(&ids).await? {
                if let Some(r) = records.iter_mut().find(|r| r.id == variant.asset_id) {
                    r.edits.push(ExportEditRecord {
                        name: variant.name,
                        recipe: serde_json::to_value(&variant.recipe).map_err(|e| AppError::internal(e.to_string()))?,
                    });
                }
            }
            // Sidecars first: the records note which ones were written.
            let mut writes = Vec::new();
            let mut targets = Vec::new();
            for (r, asset) in records.iter().enumerate() {
                for (l, location) in asset.locations.iter().enumerate() {
                    let Some(folder) = sidecar_folder.get(&location.root_id) else {
                        continue;
                    };
                    let rel = format!("xmp/{folder}/{}.xmp", location.relative_path);
                    writes.push(ExportWrite {
                        rel: rel.clone(),
                        bytes: xmp(asset, location, &album_paths).into_bytes(),
                        append: false,
                    });
                    targets.push((r, l, rel));
                }
            }
            let results = storage.write_export_files(dir, writes).await?;
            if export.include_originals {
                self.copy_originals(
                    export,
                    dir,
                    &mut records,
                    &storage_roots,
                    &sidecar_folder,
                    &mut counts,
                    &mut copied,
                    progress,
                    cancel,
                )
                .await?;
                if cancel.is_cancelled() {
                    return Ok(());
                }
            }
            for ((r, l, rel), skipped) in targets.into_iter().zip(results) {
                match skipped {
                    None => {
                        records[r].locations[l].sidecar = Some(rel);
                        counts.sidecars += 1;
                    }
                    Some(reason) => {
                        counts.sidecars_skipped += 1;
                        progress.warning_count += 1;
                        catalog
                            .add_job_issue(export.job_id, IssueSeverity::Warning, &rel, &reason)
                            .await?;
                    }
                }
            }
            let mut jsonl = String::new();
            let mut csv = String::new();
            for asset in &records {
                jsonl.push_str(&serde_json::to_string(asset).map_err(|e| AppError::internal(e.to_string()))?);
                jsonl.push('\n');
                csv_rows(&mut csv, asset, &roots, &album_paths);
                counts.locations += asset.locations.len() as u64;
            }
            storage
                .write_export_files(
                    dir,
                    vec![
                        ExportWrite {
                            rel: "assets.jsonl".into(),
                            bytes: jsonl.into_bytes(),
                            append: true,
                        },
                        ExportWrite {
                            rel: "assets.csv".into(),
                            bytes: csv.into_bytes(),
                            append: true,
                        },
                    ],
                )
                .await?;
            counts.assets += records.len() as u64;
            progress.processed = counts.assets;
            progress.added = counts.sidecars;
            export.assets = counts.assets;
            catalog.update_job_progress(export.job_id, progress).await?;
            catalog.update_export(export).await?;
            self.publish_job(export.job_id).await;
        }

        let mut orders = catalog.album_orders(export.library_id, export.include_trashed).await?;
        let album_records: Vec<ExportAlbumRecord> = albums
            .iter()
            .map(|a| ExportAlbumRecord {
                id: a.id,
                parent_id: a.parent_id,
                kind: a.kind,
                name: a.name.clone(),
                path: album_paths.get(&a.id).cloned().unwrap_or_else(|| a.name.clone()),
                order: orders.remove(&a.id).unwrap_or_default(),
                cover_id: a.cover_id.filter(|_| a.cover_chosen),
            })
            .collect();
        let smart_records: Vec<_> = smart
            .iter()
            .map(|s| json!({ "id": s.id, "name": s.name, "rule": s.rule }))
            .collect();
        storage
            .write_export_files(
                dir,
                vec![
                    ExportWrite {
                        rel: "albums.json".into(),
                        bytes: pretty(&album_records)?,
                        append: false,
                    },
                    ExportWrite {
                        rel: "smart_albums.json".into(),
                        bytes: pretty(&smart_records)?,
                        append: false,
                    },
                    ExportWrite {
                        rel: "README.txt".into(),
                        bytes: readme(export.include_originals).into_bytes(),
                        append: false,
                    },
                ],
            )
            .await?;
        if cancel.is_cancelled() {
            return Ok(());
        }
        let files = storage.export_checksums(dir).await?;
        for file in &files {
            if let Some(sha256) = copied.get(&file.path)
                && *sha256 != file.sha256
            {
                return Err(AppError::Internal(format!(
                    "the copy of '{}' differs from the original after writing",
                    file.path
                )));
            }
        }
        let manifest = ExportManifest {
            format: EXPORT_FORMAT.into(),
            format_version: EXPORT_FORMAT_VERSION,
            kind: if export.include_originals { "full" } else { "metadata" }.into(),
            generator: format!("imgstow {}", env!("CARGO_PKG_VERSION")),
            created_at: export.created_at,
            library: ExportLibrary {
                id: library.id,
                name: library.name,
            },
            include_trashed: export.include_trashed,
            counts,
            roots,
            files,
        };
        let bytes = pretty(&manifest)?;
        export.files = manifest.files.len() as u64 + 1;
        export.bytes = manifest.files.iter().map(|f| f.size).sum::<u64>() + bytes.len() as u64;
        storage
            .write_export_files(
                dir,
                vec![ExportWrite {
                    rel: "manifest.json".into(),
                    bytes,
                    append: false,
                }],
            )
            .await?;
        // Flush the manifest too (its own checksum is not listed).
        storage.flush_export_file(dir, "manifest.json").await?;
        Ok(())
    }

    /// Copies the originals of one page of records (full export) and notes
    /// in each location where its copy is.
    #[allow(clippy::too_many_arguments)]
    async fn copy_originals(
        &self,
        export: &Export,
        dir: &Path,
        records: &mut [ExportAssetRecord],
        roots: &HashMap<StorageRootId, StorageRoot>,
        folders: &HashMap<StorageRootId, String>,
        counts: &mut ExportCounts,
        copied: &mut HashMap<String, String>,
        progress: &mut JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let catalog = &self.inner.catalog;
        let mut reported = std::time::Instant::now();
        for (n, asset) in records.iter_mut().enumerate() {
            for location in &mut asset.locations {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                let (Some(root), Some(folder)) = (roots.get(&location.root_id), folders.get(&location.root_id)) else {
                    continue;
                };
                let rel = format!("originals/{folder}/{}", location.relative_path);
                let outcome = if location.presence != Presence::Present {
                    Err("missing at the last scan; not copied".to_owned())
                } else {
                    match RelativeMediaPath::new(&location.relative_path) {
                        Ok(path) => self.inner.storage.copy_into_export(root, &path, dir, &rel).await?,
                        Err(err) => Err(format!("invalid path ({err})")),
                    }
                };
                match outcome {
                    Ok(sum) => {
                        if sum.sha256 != location.sha256 {
                            progress.warning_count += 1;
                            catalog
                                .add_job_issue(
                                    export.job_id,
                                    IssueSeverity::Warning,
                                    &rel,
                                    "changed since the last scan; the copy has the current content",
                                )
                                .await?;
                        }
                        copied.insert(rel.clone(), sum.sha256);
                        location.original = Some(rel);
                        counts.originals += 1;
                    }
                    Err(reason) => {
                        counts.originals_skipped += 1;
                        progress.warning_count += 1;
                        catalog
                            .add_job_issue(export.job_id, IssueSeverity::Warning, &rel, &reason)
                            .await?;
                    }
                }
            }
            // Large files: show progress within a page.
            if reported.elapsed() >= std::time::Duration::from_secs(1) {
                reported = std::time::Instant::now();
                progress.processed = counts.assets + n as u64 + 1;
                catalog.update_job_progress(export.job_id, progress).await?;
                self.publish_job(export.job_id).await;
            }
        }
        Ok(())
    }

    /// Removes the unfinished folders of exports interrupted by a crash.
    pub async fn recover_exports(&self) -> AppResult<u64> {
        let mut n = 0;
        for mut export in self.inner.catalog.exports_with_status(ExportStatus::Running).await? {
            let dir = Path::new(&export.parent).join(&export.folder);
            let message = match self.inner.storage.remove_partial_export(&dir).await {
                Ok(()) => "interrupted; the unfinished export was removed".to_owned(),
                Err(err) => format!("interrupted; the unfinished export could not be removed ({err})"),
            };
            export.status = ExportStatus::Failed;
            export.message = Some(message);
            export.files = 0;
            export.bytes = 0;
            self.inner.catalog.update_export(&export).await?;
            n += 1;
        }
        Ok(n)
    }
}

// ----- building blocks ---------------------------------------------------------

fn readme(full: bool) -> String {
    let (title, intro, originals) = if full {
        (
            "imgstow full export",
            "This folder holds the organisation of a library and a copy of its photos\n\
             and videos. The originals in the library were not changed.\n",
            "originals/         a copy of every original, in the folder layout of the library\n",
        )
    } else {
        (
            "imgstow metadata export",
            "This folder holds the organisation of a library, not the photos and videos\n\
             themselves. Originals were not changed.\n",
            "",
        )
    };
    format!("{title} (format imgstow.export, version 1)\n\n{intro}\n{README}{originals}")
}

const README: &str = "manifest.json      format, library, counts, folders and the SHA-256 of every file\n\
assets.jsonl       one medium per line (JSON)\n\
assets.csv         one row per file, for spreadsheets (UTF-8)\n\
albums.json        albums and album folders\n\
smart_albums.json  smart album rules\n\
xmp/               one XMP sidecar per file, in the folder layout of the library;\n\
                   copy one next to its original as <file name>.xmp to use it in\n\
                   other programs (rating, tags, capture time)\n";

fn pretty<T: Serialize>(value: &T) -> AppResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| AppError::internal(e.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn record(row: ExportAssetRow) -> ExportAssetRecord {
    ExportAssetRecord {
        id: row.id,
        kind: row.kind,
        format: row.format,
        capture: ExportCapture {
            local: row.capture_local,
            offset: row.capture_offset,
            source: row.capture_source,
        },
        width: row.width,
        height: row.height,
        orientation: row.orientation,
        duration_ms: row.duration_ms,
        camera_make: row.camera_make,
        camera_model: row.camera_model,
        lens_model: row.lens_model,
        gps_latitude: row.gps_latitude,
        gps_longitude: row.gps_longitude,
        video_codec: row.video_codec,
        audio_codec: row.audio_codec,
        rating: row.rating,
        favorite: row.favorite,
        flag: row.flag,
        tags: row.tags,
        albums: row.albums,
        trashed_at: row.trashed_at,
        revision: row.revision,
        locations: row
            .locations
            .into_iter()
            .map(|l| ExportLocationRecord {
                root_id: l.root_id,
                relative_path: l.relative_path,
                size_bytes: l.size_bytes,
                sha256: l.sha256,
                presence: l.presence,
                sidecar: None,
                original: None,
            })
            .collect(),
        edits: Vec::new(),
    }
}

/// A folder or file name that is valid on Windows, macOS and Linux.
pub(crate) fn safe_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).trim_start_matches('.');
    let cleaned: String = cleaned.chars().take(80).collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

/// Roots with a distinct sidecar folder each (case-insensitively).
fn export_roots(roots: &[StorageRoot]) -> Vec<ExportRoot> {
    let mut taken = HashSet::new();
    roots
        .iter()
        .map(|root| {
            let base = safe_name(&root.display_name, "folder");
            let mut name = base.clone();
            let mut n = 2;
            while !taken.insert(name.to_lowercase()) {
                name = format!("{base} ({n})");
                n += 1;
            }
            ExportRoot {
                id: root.id,
                display_name: root.display_name.clone(),
                location: root.location.clone(),
                access_mode: root.access_mode,
                sidecar_folder: name,
            }
        })
        .collect()
}

/// Album id -> names from the top level down, joined with `/`.
fn album_paths(albums: &[Album]) -> HashMap<AlbumId, String> {
    let by_id: HashMap<AlbumId, &Album> = albums.iter().map(|a| (a.id, a)).collect();
    albums
        .iter()
        .map(|album| {
            let mut names = vec![album.name.as_str()];
            let mut parent = album.parent_id;
            let mut depth = 0;
            while let Some(p) = parent.and_then(|p| by_id.get(&p)) {
                names.push(p.name.as_str());
                parent = p.parent_id;
                depth += 1;
                if depth > 64 {
                    break;
                }
            }
            names.reverse();
            (album.id, names.join("/"))
        })
        .collect()
}

pub(crate) fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Characters XML 1.0 cannot carry are dropped.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn bag(out: &mut String, property: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    let _ = writeln!(out, "   <{property}>\n    <rdf:Bag>");
    for v in values {
        let _ = writeln!(out, "     <rdf:li>{}</rdf:li>", xml_escape(v));
    }
    let _ = writeln!(out, "    </rdf:Bag>\n   </{property}>");
}

/// A standard XMP sidecar for one file of a medium: rating, keywords (flat
/// and hierarchical), capture time when it comes from the original's
/// metadata, and imgstow's own properties in its namespace.
pub fn xmp(asset: &ExportAssetRecord, location: &ExportLocationRecord, albums: &HashMap<AlbumId, String>) -> String {
    let mut out = String::new();
    out.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    let _ = writeln!(
        out,
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"imgstow {}\">",
        env!("CARGO_PKG_VERSION")
    );
    out.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    out.push_str("  <rdf:Description rdf:about=\"\"\n");
    out.push_str("    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n");
    out.push_str("    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n");
    out.push_str("    xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\"\n");
    out.push_str("    xmlns:exif=\"http://ns.adobe.com/exif/1.0/\"\n");
    out.push_str("    xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"\n");
    let _ = writeln!(out, "    xmlns:imgstow=\"{XMP_NAMESPACE}\"");
    if asset.rating > 0 {
        let _ = writeln!(out, "    xmp:Rating=\"{}\"", asset.rating);
    }
    if matches!(
        asset.capture.source,
        CaptureTimeSource::ExifOriginal | CaptureTimeSource::ExifDigitized | CaptureTimeSource::ContainerCreation
    ) {
        let when = format!(
            "{}{}",
            asset.capture.local,
            asset.capture.offset.as_deref().unwrap_or("")
        );
        let when = xml_escape(&when);
        let _ = writeln!(out, "    exif:DateTimeOriginal=\"{when}\"");
        let _ = writeln!(out, "    photoshop:DateCreated=\"{when}\"");
        let _ = writeln!(out, "    xmp:CreateDate=\"{when}\"");
    }
    let _ = writeln!(out, "    imgstow:AssetId=\"{}\"", asset.id);
    let _ = writeln!(out, "    imgstow:ContentSHA256=\"{}\"", xml_escape(&location.sha256));
    let _ = writeln!(
        out,
        "    imgstow:Favorite=\"{}\"",
        if asset.favorite { "True" } else { "False" }
    );
    if asset.flag != Flag::None {
        let _ = writeln!(out, "    imgstow:Flag=\"{}\"", asset.flag.as_str());
    }
    out.push_str("   >\n");
    let mut leaves: Vec<String> = asset
        .tags
        .iter()
        .map(|t| t.rsplit('/').next().unwrap_or(t).to_owned())
        .collect();
    leaves.sort();
    leaves.dedup();
    bag(&mut out, "dc:subject", &leaves);
    let hierarchical: Vec<String> = asset.tags.iter().map(|t| t.replace('/', "|")).collect();
    bag(&mut out, "lr:hierarchicalSubject", &hierarchical);
    let mut album_names: Vec<String> = asset.albums.iter().filter_map(|a| albums.get(a).cloned()).collect();
    album_names.sort();
    bag(&mut out, "imgstow:Albums", &album_names);
    out.push_str("  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    out
}

const CSV_COLUMNS: &[&str] = &[
    "asset_id",
    "kind",
    "format",
    "capture_local",
    "capture_offset",
    "capture_source",
    "width",
    "height",
    "rating",
    "favorite",
    "flag",
    "tags",
    "albums",
    "trashed_at",
    "folder",
    "relative_path",
    "size_bytes",
    "sha256",
    "presence",
];

fn csv_header() -> String {
    format!("{}\r\n", CSV_COLUMNS.join(","))
}

/// One CSV field (RFC 4180). Text that a spreadsheet would run as a formula
/// gets a leading apostrophe.
fn csv_field(out: &mut String, value: &str) {
    let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&guarded.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(&guarded);
    }
}

fn csv_rows(out: &mut String, asset: &ExportAssetRecord, roots: &[ExportRoot], albums: &HashMap<AlbumId, String>) {
    let mut album_names: Vec<String> = asset.albums.iter().filter_map(|a| albums.get(a).cloned()).collect();
    album_names.sort();
    let shared = [
        asset.id.to_string(),
        asset.kind.as_str().to_owned(),
        asset.format.as_str().to_owned(),
        asset.capture.local.clone(),
        asset.capture.offset.clone().unwrap_or_default(),
        asset.capture.source.as_str().to_owned(),
        asset.width.map(|v| v.to_string()).unwrap_or_default(),
        asset.height.map(|v| v.to_string()).unwrap_or_default(),
        asset.rating.to_string(),
        asset.favorite.to_string(),
        asset.flag.as_str().to_owned(),
        asset.tags.join("; "),
        album_names.join("; "),
        asset
            .trashed_at
            .and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok())
            .unwrap_or_default(),
    ];
    for location in &asset.locations {
        let folder = roots
            .iter()
            .find(|r| r.id == location.root_id)
            .map(|r| r.display_name.as_str())
            .unwrap_or("");
        let size = location.size_bytes.to_string();
        let fields = shared.iter().map(String::as_str).chain([
            folder,
            location.relative_path.as_str(),
            size.as_str(),
            location.sha256.as_str(),
            location.presence.as_str(),
        ]);
        for (i, field) in fields.enumerate() {
            if i > 0 {
                out.push(',');
            }
            csv_field(out, field);
        }
        out.push_str("\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset() -> ExportAssetRecord {
        ExportAssetRecord {
            id: "01900000-0000-7000-8000-000000000001".parse().unwrap(),
            kind: MediaKind::Image,
            format: MediaFormat::Jpeg,
            capture: ExportCapture {
                local: "2024-03-17T10:42:00".into(),
                offset: Some("+01:00".into()),
                source: CaptureTimeSource::ExifOriginal,
            },
            width: Some(4000),
            height: Some(3000),
            orientation: Some(1),
            duration_ms: None,
            camera_make: None,
            camera_model: None,
            lens_model: None,
            gps_latitude: None,
            gps_longitude: None,
            video_codec: None,
            audio_codec: None,
            rating: 4,
            favorite: true,
            flag: Flag::Pick,
            tags: vec!["Reisen/Italien/Rom".into(), "Tom & Jerry".into()],
            albums: vec!["01900000-0000-7000-8000-0000000000a1".parse().unwrap()],
            trashed_at: None,
            revision: 3,
            locations: vec![ExportLocationRecord {
                root_id: "01900000-0000-7000-8000-0000000000f1".parse().unwrap(),
                relative_path: "2024/=cmd.jpg".into(),
                size_bytes: 12,
                sha256: "ab".repeat(32),
                presence: Presence::Present,
                sidecar: None,
                original: None,
            }],
            edits: Vec::new(),
        }
    }

    #[test]
    fn xmp_carries_rating_keywords_time_and_own_properties() {
        let a = asset();
        let albums = HashMap::from([(a.albums[0], "Ferien/<Rom>".to_owned())]);
        let x = xmp(&a, &a.locations[0], &albums);
        assert!(x.starts_with("<?xpacket begin=\"\u{feff}\""));
        assert!(x.contains("xmp:Rating=\"4\""));
        assert!(x.contains("exif:DateTimeOriginal=\"2024-03-17T10:42:00+01:00\""));
        assert!(x.contains("<rdf:li>Rom</rdf:li>"));
        assert!(x.contains("<rdf:li>Tom &amp; Jerry</rdf:li>"));
        assert!(x.contains("<rdf:li>Reisen|Italien|Rom</rdf:li>"));
        assert!(x.contains("<rdf:li>Ferien/&lt;Rom&gt;</rdf:li>"));
        assert!(x.contains("imgstow:Flag=\"pick\""));
        assert!(x.contains("imgstow:Favorite=\"True\""));
        assert!(x.trim_end().ends_with("<?xpacket end=\"w\"?>"));
        // A capture time from the file date is not claimed as the original's.
        let mut b = asset();
        b.capture.source = CaptureTimeSource::FileModified;
        b.rating = 0;
        let x = xmp(&b, &b.locations[0], &HashMap::new());
        assert!(!x.contains("DateTimeOriginal"));
        assert!(!x.contains("xmp:Rating"));
    }

    #[test]
    fn csv_quotes_and_defuses_formulas() {
        let mut out = String::new();
        for v in ["plain", "a,b", "say \"hi\"", "=1+1", "-2", "@x"] {
            csv_field(&mut out, v);
            out.push('|');
        }
        assert_eq!(out, "plain|\"a,b\"|\"say \"\"hi\"\"\"|'=1+1|'-2|'@x|");
        let a = asset();
        let roots = vec![ExportRoot {
            id: a.locations[0].root_id,
            display_name: "Fotos".into(),
            location: "/x".into(),
            access_mode: AccessMode::ReadOnly,
            sidecar_folder: "Fotos".into(),
        }];
        let mut rows = String::new();
        csv_rows(&mut rows, &a, &roots, &HashMap::new());
        assert_eq!(rows.matches("\r\n").count(), 1);
        assert_eq!(csv_header().split(',').count(), CSV_COLUMNS.len());
        assert!(rows.contains(",Fotos,'2024/=cmd.jpg,") || rows.contains(",Fotos,2024/=cmd.jpg,"));
    }

    #[test]
    fn names_are_safe_and_distinct() {
        assert_eq!(safe_name("Fam: <2024>?", "x"), "Fam_ _2024__");
        assert_eq!(safe_name(" ...", "x"), "x");
        assert_eq!(safe_name("..hidden", "x"), "hidden");
    }
}
