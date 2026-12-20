//! Importing imgstow's own full exports (IMP-04, ADR 0053).
//!
//! A full export (`docs/formats/export-v1.md`, `kind` `full`) holds a copy of
//! every original under `originals/`. Chosen as an import source, its
//! manifest is checked first; the originals are imported like any folder, but
//! only when their SHA-256 is the one the manifest lists, and media that were
//! in the trash are left out. After the copy, the export's organisation is
//! applied by content (ADR 0022) in its own job.

use crate::apply_export::ApplyMode;
use crate::error::{AppError, AppResult};
use crate::model::Import;
use crate::service::App;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use utoipa::ToSchema;

/// The folder of a full export's originals.
const ORIGINALS: &str = "originals";

/// What an import of an imgstow export shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct ImportedExport {
    /// Name of the exported library.
    pub library_name: String,
    /// Media that were in the exported library's trash, left out.
    pub trashed: u64,
}

/// A full export found in an import source.
#[derive(Debug, Clone)]
pub(crate) struct ExportSource {
    pub manifest_sha256: String,
    pub library_name: String,
    pub media_root: String,
}

/// What the plan checks the originals against, by path below `originals/`.
pub(crate) struct ExportExpectations {
    pub sha256: HashMap<String, String>,
    pub trashed: HashSet<String>,
}

impl App {
    /// A full imgstow export in `source`, checked; `None` when the folder has
    /// no manifest. A metadata export (no media) is refused with a hint.
    pub(crate) async fn export_source(&self, source: &Path) -> AppResult<Option<ExportSource>> {
        if !tokio::fs::try_exists(source.join("manifest.json"))
            .await
            .unwrap_or(false)
        {
            return Ok(None);
        }
        let folder = source.to_str().ok_or_else(|| {
            AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into())
        })?;
        let export = self.load_export(folder).await?;
        if export.manifest.kind != "full" {
            return Err(AppError::InvalidInput(
                "this export holds no photos or videos, only their organisation; apply it to a library that has the media instead".into(),
            ));
        }
        let media_root = source.join(ORIGINALS);
        if !tokio::fs::try_exists(&media_root).await.unwrap_or(false) {
            return Err(AppError::InvalidInput(
                "the export's originals folder is missing".into(),
            ));
        }
        Ok(Some(ExportSource {
            manifest_sha256: export.manifest_sha256,
            library_name: export.manifest.library.name,
            media_root: media_root.to_str().map(str::to_owned).ok_or_else(|| {
                AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into())
            })?,
        }))
    }

    /// Reads the export again for the plan; it must be the one that was chosen.
    pub(crate) async fn export_expectations(
        &self,
        import: &Import,
        manifest_sha256: &str,
    ) -> AppResult<ExportExpectations> {
        let export = self.load_export(&import.source).await?;
        if export.manifest_sha256 != manifest_sha256 {
            return Err(AppError::Conflict(
                "the export changed since it was chosen; start the import again".into(),
            ));
        }
        let prefix = format!("{ORIGINALS}/");
        let sha256 = export
            .manifest
            .files
            .iter()
            .filter_map(|f| f.path.strip_prefix(&prefix).map(|p| (p.to_owned(), f.sha256.clone())))
            .collect();
        let trashed = export
            .assets
            .iter()
            .filter(|a| a.trashed_at.is_some())
            .flat_map(|a| a.locations.iter())
            .filter_map(|l| l.original.as_deref()?.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        Ok(ExportExpectations { sha256, trashed })
    }

    /// After the copy: the export's organisation, applied by content.
    pub(crate) async fn apply_imported_export(&self, import: &Import, manifest_sha256: &str) -> AppResult<()> {
        self.start_apply_export(import.library_id, &import.source, ApplyMode::Fill, manifest_sha256)
            .await
            .map(|_| ())
    }
}
