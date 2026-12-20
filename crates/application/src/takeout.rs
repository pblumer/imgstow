//! Google Takeout (IMP-03, ADR 0051): what a Takeout export holds, as the
//! storage provider reads it. The import engine uses it to plan an import
//! from archives or an extracted folder; the parsing and the safe extraction
//! live in the `imgstow-takeout` crate.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use utoipa::ToSchema;

/// What a source folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TakeoutSource {
    /// Not a Google Takeout export: an ordinary folder import.
    None,
    /// Takeout archives (`takeout-*.zip`, `.tgz`), in part order.
    Archives(Vec<PathBuf>),
    /// An extracted export: the Google Photos folder inside it.
    Folder(PathBuf),
}

/// Limits for extracting archives (zip bombs, path tricks, disk space).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractLimits {
    /// Most bytes of all extracted files together.
    pub max_total_bytes: u64,
    /// Most bytes of one extracted file.
    pub max_file_bytes: u64,
    /// Most entries read from all archives together.
    pub max_entries: u64,
    /// Most bytes of one JSON sidecar.
    pub max_json_bytes: u64,
    /// Largest ratio of extracted to compressed size of one entry (above
    /// `ratio_floor_bytes`).
    pub max_ratio: u64,
    pub ratio_floor_bytes: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_total_bytes: u64::MAX,
            max_file_bytes: 64 << 30,
            max_entries: 2_000_000,
            max_json_bytes: 1 << 20,
            max_ratio: 200,
            ratio_floor_bytes: 16 << 20,
        }
    }
}

/// What the extraction did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractReport {
    pub files: u64,
    pub bytes: u64,
    /// Entries left out on purpose (other Google products, other file types).
    pub ignored: u64,
    /// Entries refused, with the reason (unsafe paths, links, limits); at most
    /// the first few hundred are kept.
    pub refused: Vec<(String, String)>,
    pub refused_count: u64,
    /// The same path in several parts with the same content: kept once.
    pub repeated: u64,
}

/// How a medium was matched with its JSON sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case", tag = "state", content = "names")]
pub enum SidecarMatch {
    Found(String),
    Missing,
    /// Several sidecars could belong to it and none could be told apart by
    /// its title: none is used.
    Ambiguous(Vec<String>),
}

/// What Google Photos recorded for one medium.
#[derive(Debug, Clone, PartialEq)]
pub struct TakeoutFile {
    pub sidecar: SidecarMatch,
    /// `photoTakenTime`, seconds since 1970 (UTC).
    pub taken_at: Option<i64>,
    /// Latitude and longitude; `geoData` (as edited in Google Photos) before
    /// `geoDataExif`; 0/0 means none.
    pub gps: Option<(f64, f64)>,
    pub description: Option<String>,
    pub favorite: bool,
    /// In the Google Photos trash: not imported.
    pub trashed: bool,
    /// Title of the album whose folder holds this file.
    pub album: Option<String>,
}

/// The media of an extracted export, by path relative to its Google Photos
/// folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakeoutIndex {
    pub files: HashMap<String, TakeoutFile>,
    /// Album folders found.
    pub albums: u64,
}

/// Counts shown in the import preview.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct TakeoutSummary {
    /// Archives read (0 for an extracted folder).
    pub archives: u64,
    pub with_sidecar: u64,
    pub without_sidecar: u64,
    /// Media whose sidecar could not be told apart from another one.
    pub ambiguous: u64,
    pub albums: u64,
    /// Media in the Google Photos trash, left out.
    pub trashed: u64,
    pub favorites: u64,
}

/// What the sidecar of one planned medium said (stored with the plan).
#[derive(Debug, Clone, PartialEq)]
pub struct TakeoutItem {
    pub seq: u64,
    pub sidecar: SidecarMatch,
    pub taken_at: Option<i64>,
    pub gps: Option<(f64, f64)>,
    pub description: Option<String>,
    pub favorite: bool,
    pub album: Option<String>,
}

/// What a Takeout import applies after its media are in the library, by
/// content (so that the repeats in album folders count too).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeoutEffect {
    pub sha256: String,
    pub favorite: bool,
    pub album: Option<String>,
}

// ----- import of a Takeout export ---------------------------------------------------

use crate::error::{AppError, AppResult};
use crate::model::{AlbumKind, AssetChanges, AssetVersion, Import, ImportSourceKind, ImportStatus, IssueSeverity};
use crate::service::{App, MAX_BATCH_ITEMS};
use imgstow_domain::{AlbumId, AssetId, ImportId, JobId, LibraryId};
use serde_json::json;

/// Space left free on the data disk when archives are extracted.
const EXTRACT_RESERVE: u64 = 1 << 30;

impl App {
    /// imgstow's folder for extracted Takeout archives, one folder per import.
    pub(crate) fn imports_dir(&self) -> PathBuf {
        self.inner.config.cache_dir.with_file_name("imports")
    }

    /// What a new import reads from: a folder, or a Takeout export in it.
    pub(crate) async fn takeout_source(&self, id: ImportId, source: &Path) -> AppResult<TakeoutPlan> {
        Ok(match self.inner.storage.detect_takeout(source).await? {
            TakeoutSource::None => TakeoutPlan::default(),
            TakeoutSource::Folder(root) => TakeoutPlan {
                kind: ImportSourceKind::Takeout,
                media_root: Some(path_string(&root)?),
                extract_dir: None,
                archives: 0,
            },
            TakeoutSource::Archives(parts) => TakeoutPlan {
                kind: ImportSourceKind::Takeout,
                media_root: None,
                extract_dir: Some(path_string(&self.imports_dir().join(id.to_string()))?),
                archives: parts.len() as u64,
            },
        })
    }

    /// Prepares the source of a Takeout import before its plan: extracts the
    /// archives (once) and reads the sidecars. Returns the folder the media are
    /// read from and its index.
    pub(crate) async fn prepare_takeout(&self, import: &Import, job: JobId) -> AppResult<(String, TakeoutIndex)> {
        let storage = &self.inner.storage;
        let root = match (&import.media_root, &import.extract_dir) {
            (Some(root), _) => root.clone(),
            (None, Some(dir)) => {
                let TakeoutSource::Archives(parts) = storage.detect_takeout(Path::new(&import.source)).await? else {
                    return Err(AppError::NotFound(
                        "the Takeout archives are no longer in the folder".into(),
                    ));
                };
                let dest = PathBuf::from(dir);
                // A leftover of an interrupted extraction is started over.
                let _ = tokio::fs::remove_dir_all(&dest).await;
                tokio::fs::create_dir_all(&dest).await.map_err(AppError::internal)?;
                let free = storage.free_space(&dest).await?.unwrap_or(u64::MAX);
                let limits = ExtractLimits {
                    max_total_bytes: free.saturating_sub(EXTRACT_RESERVE),
                    ..ExtractLimits::default()
                };
                let report = storage.extract_takeout(&parts, &dest, limits).await?;
                for (entry, reason) in &report.refused {
                    let _ = self
                        .inner
                        .catalog
                        .add_job_issue(job, IssueSeverity::Warning, entry, reason)
                        .await;
                }
                if report.refused_count > report.refused.len() as u64 {
                    let more = report.refused_count - report.refused.len() as u64;
                    let _ = self
                        .inner
                        .catalog
                        .add_job_issue(
                            job,
                            IssueSeverity::Warning,
                            "archives",
                            &format!("{more} more entries refused"),
                        )
                        .await;
                }
                let photos = match storage.detect_takeout(&dest.join("Takeout")).await? {
                    TakeoutSource::Folder(root) => root,
                    _ => {
                        return Err(AppError::InvalidInput(
                            "the archives hold no Google Photos media with their JSON files".into(),
                        ));
                    }
                };
                let root = path_string(&photos)?;
                self.inner.catalog.set_import_media_root(import.id, &root).await?;
                root
            }
            (None, None) => return Err(AppError::Internal("a Takeout import without a source folder".into())),
        };
        let index = storage.takeout_index(Path::new(&root)).await?;
        Ok((root, index))
    }

    /// After the copy: favourites and album folders of the export, for the
    /// media this import added (ADR 0051). Albums with the same name at the
    /// top level are reused; nothing is removed or unmarked.
    pub(crate) async fn apply_takeout(&self, id: ImportId, library: LibraryId) -> AppResult<()> {
        let catalog = &self.inner.catalog;
        let effects = catalog.import_takeout_effects(id).await?;
        let mut favorites = Vec::new();
        let mut albums: HashMap<String, Vec<AssetId>> = HashMap::new();
        let mut seen = std::collections::HashSet::new();
        for effect in effects {
            let Some(asset) = catalog.asset_with_content(library, &effect.sha256).await? else {
                continue;
            };
            if effect.favorite && seen.insert(asset) {
                favorites.push(asset);
            }
            if let Some(album) = effect.album {
                let list = albums.entry(album).or_default();
                if !list.contains(&asset) {
                    list.push(asset);
                }
            }
        }
        for chunk in favorites.chunks(MAX_BATCH_ITEMS) {
            let mut items = Vec::with_capacity(chunk.len());
            for asset in chunk {
                if let Some(detail) = catalog.get_asset(*asset).await?
                    && !detail.summary.favorite
                {
                    items.push(AssetVersion {
                        id: *asset,
                        revision: detail.summary.revision,
                    });
                }
            }
            if !items.is_empty() {
                let changes = AssetChanges {
                    favorite: Some(true),
                    ..AssetChanges::default()
                };
                self.update_assets(library, items, changes).await?;
            }
        }
        let mut names: Vec<_> = albums.into_iter().collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, assets) in names {
            let album = self.takeout_album(library, &name).await?;
            for chunk in assets.chunks(MAX_BATCH_ITEMS) {
                self.change_album_items(album, chunk.to_vec(), Vec::new()).await?;
            }
        }
        catalog
            .append_audit(
                "import.takeout",
                &id.to_string(),
                json!({ "favorites": favorites.len() }),
            )
            .await?;
        Ok(())
    }

    /// The top-level album of that name, made when missing.
    async fn takeout_album(&self, library: LibraryId, name: &str) -> AppResult<AlbumId> {
        let name: String = name.chars().take(200).collect();
        let existing = self
            .list_albums(library)
            .await?
            .into_iter()
            .find(|a| a.parent_id.is_none() && a.kind == AlbumKind::Album && a.name == name.trim());
        match existing {
            Some(album) => Ok(album.id),
            None => Ok(self.create_album(library, None, AlbumKind::Album, &name).await?.id),
        }
    }

    /// Removes the extracted archives of an import that no longer needs them.
    pub(crate) async fn remove_extracted(&self, import: &Import) {
        if let Some(dir) = &import.extract_dir {
            let dir = PathBuf::from(dir);
            // Only folders imgstow made for imports.
            if dir.parent() == Some(self.imports_dir().as_path())
                && let Err(err) = tokio::fs::remove_dir_all(&dir).await
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(%err, "extracted Takeout archives could not be removed");
            }
        }
    }

    /// At startup: removes extraction folders of imports that are over or unknown.
    pub(crate) async fn sweep_extracted(&self) -> AppResult<u64> {
        let dir = self.imports_dir();
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            return Ok(0);
        };
        let mut removed = 0;
        while let Ok(Some(entry)) = entries.next_entry().await {
            let keep = match entry.file_name().to_str().and_then(|n| n.parse::<ImportId>().ok()) {
                Some(id) => self.inner.catalog.get_import(id).await?.is_some_and(|i| {
                    matches!(
                        i.status,
                        ImportStatus::Planning | ImportStatus::Planned | ImportStatus::Copying
                    )
                }),
                None => false,
            };
            if !keep && tokio::fs::remove_dir_all(entry.path()).await.is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Source of a new import (see [`App::takeout_source`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct TakeoutPlan {
    pub kind: ImportSourceKind,
    pub media_root: Option<String>,
    pub extract_dir: Option<String>,
    pub archives: u64,
}

fn path_string(path: &Path) -> AppResult<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into()))
}
