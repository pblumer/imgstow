//! Application service: the single entry point used by all hosts.

use crate::error::{AppError, AppResult};
use crate::model::*;
use crate::ports::{CatalogRepository, MetadataReader, StorageProvider, ThumbnailRenderer};
use imgstow_domain::{AccessMode, AssetId, Availability, JobId, JobStatus, LibraryId, StorageRootId};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

/// Which folders a client may register as referenced storage roots.
#[derive(Debug, Clone)]
pub enum FolderPolicy {
    /// Desktop: the local OS user may reference any folder they can read.
    AnyLocalFolder,
    /// Server: only folders below operator-configured media roots.
    AllowList(Vec<PathBuf>),
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub folder_policy: FolderPolicy,
    /// Directory for regenerable derivatives (thumbnails).
    pub cache_dir: PathBuf,
    /// Maximum number of concurrent thumbnail renders.
    pub thumbnail_concurrency: usize,
}

pub(crate) struct Inner {
    pub(crate) catalog: Arc<dyn CatalogRepository>,
    pub(crate) storage: Arc<dyn StorageProvider>,
    pub(crate) metadata: Arc<dyn MetadataReader>,
    pub(crate) renderer: Arc<dyn ThumbnailRenderer>,
    pub(crate) config: AppConfig,
    pub(crate) running: Mutex<HashMap<JobId, CancellationToken>>,
    pub(crate) thumbnail_slots: Arc<Semaphore>,
}

/// Cloneable handle to the application.
#[derive(Clone)]
pub struct App {
    pub(crate) inner: Arc<Inner>,
}

pub const MAX_LIBRARY_NAME_CHARS: usize = 120;

impl App {
    pub fn new(
        catalog: Arc<dyn CatalogRepository>,
        storage: Arc<dyn StorageProvider>,
        metadata: Arc<dyn MetadataReader>,
        renderer: Arc<dyn ThumbnailRenderer>,
        config: AppConfig,
    ) -> Self {
        let slots = config.thumbnail_concurrency.max(1);
        Self {
            inner: Arc::new(Inner {
                catalog,
                storage,
                metadata,
                renderer,
                config,
                running: Mutex::new(HashMap::new()),
                thumbnail_slots: Arc::new(Semaphore::new(slots)),
            }),
        }
    }

    /// Recovery after start: jobs of a previous process that did not finish are
    /// marked as interrupted. Scans are idempotent and can simply be re-run.
    pub async fn recover(&self) -> AppResult<u64> {
        let n = self.inner.catalog.mark_stale_jobs_interrupted().await?;
        if n > 0 {
            tracing::warn!(count = n, "marked jobs of a previous run as interrupted");
        }
        Ok(n)
    }

    pub fn config(&self) -> &AppConfig {
        &self.inner.config
    }

    // ----- libraries -------------------------------------------------------

    pub async fn create_library(&self, name: &str) -> AppResult<Library> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_LIBRARY_NAME_CHARS || name.chars().any(char::is_control) {
            return Err(AppError::InvalidInput(format!(
                "library name must be 1 to {MAX_LIBRARY_NAME_CHARS} characters without control characters"
            )));
        }
        let library = Library {
            id: LibraryId::new(),
            name: name.to_owned(),
            created_at: OffsetDateTime::now_utc(),
        };
        self.inner.catalog.create_library(&library).await?;
        self.inner
            .catalog
            .append_audit(
                "library.create",
                &library.id.to_string(),
                json!({ "name": library.name }),
            )
            .await?;
        Ok(library)
    }

    pub async fn list_libraries(&self) -> AppResult<Vec<Library>> {
        self.inner.catalog.list_libraries().await
    }

    async fn require_library(&self, id: LibraryId) -> AppResult<Library> {
        self.inner
            .catalog
            .get_library(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("library {id}")))
    }

    // ----- storage roots ---------------------------------------------------

    /// Registers an existing folder as a referenced, read-only storage root.
    /// Originals below it are never modified, moved or deleted.
    pub async fn add_referenced_folder(&self, library: LibraryId, location: &str) -> AppResult<StorageRoot> {
        self.require_library(library).await?;
        let canonical = self.inner.storage.resolve_folder(location).await?;
        self.check_folder_policy(&canonical)?;

        let existing = self.inner.catalog.list_storage_roots(library).await?;
        for root in &existing {
            let other = Path::new(&root.location);
            if other == canonical {
                return Err(AppError::Conflict("this folder is already part of the library".into()));
            }
            if canonical.starts_with(other) || other.starts_with(&canonical) {
                return Err(AppError::Conflict(format!(
                    "folder overlaps with the existing folder '{}'; nested folders would catalog files twice",
                    root.display_name
                )));
            }
        }

        let location = canonical
            .to_str()
            .ok_or_else(|| AppError::Unsupported("folder paths that are not valid UTF-8 are not supported yet".into()))?
            .to_owned();
        let display_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&location)
            .to_owned();
        let root = StorageRoot {
            id: StorageRootId::new(),
            library_id: library,
            provider: ProviderKind::Filesystem,
            location,
            display_name,
            access_mode: AccessMode::ReadOnly,
            availability: Availability::Online,
            created_at: OffsetDateTime::now_utc(),
            last_scan_at: None,
        };
        self.inner.catalog.insert_storage_root(&root).await?;
        self.inner
            .catalog
            .append_audit(
                "storage_root.add",
                &root.id.to_string(),
                json!({ "library": library.to_string(), "provider": "filesystem", "access_mode": "read_only" }),
            )
            .await?;
        Ok(root)
    }

    fn check_folder_policy(&self, canonical: &Path) -> AppResult<()> {
        match &self.inner.config.folder_policy {
            FolderPolicy::AnyLocalFolder => Ok(()),
            FolderPolicy::AllowList(allowed) => {
                if allowed.iter().any(|a| canonical.starts_with(a)) {
                    Ok(())
                } else {
                    Err(AppError::Forbidden(
                        "this folder is outside the media folders configured for this server".into(),
                    ))
                }
            }
        }
    }

    pub async fn list_storage_roots(&self, library: LibraryId) -> AppResult<Vec<StorageRoot>> {
        self.require_library(library).await?;
        self.inner.catalog.list_storage_roots(library).await
    }

    pub fn storage_capabilities(&self, root: &StorageRoot) -> crate::ports::StorageCapabilities {
        self.inner.storage.capabilities(root.access_mode)
    }

    // ----- jobs ------------------------------------------------------------

    /// Starts an incremental scan of a storage root as a durable job.
    pub async fn start_scan(&self, root_id: StorageRootId) -> AppResult<Job> {
        let root = self
            .inner
            .catalog
            .get_storage_root(root_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("storage root {root_id}")))?;
        if let Some(active) = self.inner.catalog.active_job_for_root(root_id).await? {
            return Err(AppError::Conflict(format!(
                "a scan of this folder is already running (job {active})"
            )));
        }
        let job = Job {
            id: JobId::new(),
            kind: JobKind::Scan,
            library_id: root.library_id,
            storage_root_id: Some(root.id),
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
            created_at: OffsetDateTime::now_utc(),
            finished_at: None,
        };
        self.inner.catalog.create_job(&job).await?;
        let cancel = CancellationToken::new();
        self.inner
            .running
            .lock()
            .map_err(|_| AppError::internal("job registry poisoned"))?
            .insert(job.id, cancel.clone());
        let app = self.clone();
        let job_id = job.id;
        tokio::spawn(async move {
            crate::scan::run_scan(app.clone(), job_id, root, cancel).await;
            if let Ok(mut running) = app.inner.running.lock() {
                running.remove(&job_id);
            }
        });
        Ok(job)
    }

    pub async fn cancel_job(&self, id: JobId) -> AppResult<Job> {
        let token = self
            .inner
            .running
            .lock()
            .map_err(|_| AppError::internal("job registry poisoned"))?
            .get(&id)
            .cloned();
        match token {
            Some(token) => token.cancel(),
            None => {
                let job = self.get_job(id).await?;
                if job.status.is_terminal() {
                    return Err(AppError::Conflict(format!("job is already {}", job.status.as_str())));
                }
            }
        }
        self.get_job(id).await
    }

    pub async fn get_job(&self, id: JobId) -> AppResult<Job> {
        self.inner
            .catalog
            .get_job(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("job {id}")))
    }

    pub async fn job_issues(&self, id: JobId, limit: u32) -> AppResult<Vec<JobItemIssue>> {
        self.get_job(id).await?;
        self.inner.catalog.list_job_issues(id, limit.clamp(1, 1000)).await
    }

    pub async fn list_jobs(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Job>> {
        self.require_library(library).await?;
        self.inner.catalog.list_jobs(library, limit.clamp(1, 200)).await
    }

    // ----- assets ----------------------------------------------------------

    pub async fn list_assets(&self, library: LibraryId, cursor: Option<&str>, limit: u32) -> AppResult<AssetPage> {
        self.require_library(library).await?;
        self.inner
            .catalog
            .list_assets(library, cursor, limit.clamp(1, 500))
            .await
    }

    pub async fn get_asset(&self, id: AssetId) -> AppResult<AssetDetail> {
        self.inner
            .catalog
            .get_asset(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("asset {id}")))
    }

    pub async fn media_tools(&self) -> Vec<ToolStatus> {
        self.inner.renderer.tools().await
    }
}
