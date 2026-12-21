//! Host wiring shared by the headless server and the desktop app: builds the
//! application with its adapters, binds a loopback listener and serves the API
//! and web UI until shutdown.

use anyhow::{Context, bail};
use imgstow_api::{AccessKey, SecurityConfig};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::storage_router::StorageRouter;
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
pub use imgstow_storage_s3::EndpointPolicy;
use imgstow_storage_s3::{S3Options, S3Storage};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub struct HostOptions {
    /// Catalog and derivative cache. Must be on a local file system.
    pub data_dir: PathBuf,
    /// Must be a loopback address in M0 (remote access needs TLS and accounts).
    pub bind: SocketAddr,
    pub folder_policy: FolderPolicy,
    /// Directory with bundled media tools, searched before `PATH`.
    pub tools_dir: Option<PathBuf>,
    pub auth: HostAuth,
    pub limits: Limits,
    /// Which S3 endpoints storage roots may reach (ADR 0047).
    pub s3_endpoints: EndpointPolicy,
}

/// How people sign in (ADR 0054).
#[derive(Debug, Clone)]
pub enum HostAuth {
    /// Desktop: one access key, handed to the window.
    AccessKey(AccessKey),
    /// Server: accounts. While there is none, the first administrator is
    /// created with `setup_token`, or with a new one when it is `None`.
    Accounts { setup_token: Option<AccessKey> },
}

/// Resource limits of the host (PERF-05, ADR 0025). `None` picks a default
/// from the number of CPUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Files a scan or import processes at the same time.
    pub scan_workers: Option<usize>,
    /// Thumbnails rendered at the same time.
    pub thumbnail_workers: Option<usize>,
    /// Size the thumbnail cache is kept below, in MiB (0: no limit).
    pub cache_size_mb: u64,
    /// Size the cache of downloaded S3 originals is kept below, in MiB.
    pub originals_cache_mb: u64,
}

/// Default size of the cache of originals downloaded from S3 storage.
pub const DEFAULT_ORIGINALS_CACHE_MB: u64 = 2048;

/// Default thumbnail cache budget: about 100,000 thumbnails.
pub const DEFAULT_CACHE_SIZE_MB: u64 = 4096;
/// Upper bound of the configurable worker counts.
pub const MAX_WORKERS: usize = 64;

impl Default for Limits {
    fn default() -> Self {
        Self {
            scan_workers: None,
            thumbnail_workers: None,
            cache_size_mb: DEFAULT_CACHE_SIZE_MB,
            originals_cache_mb: DEFAULT_ORIGINALS_CACHE_MB,
        }
    }
}

/// A running API listener.
pub struct RunningHost {
    pub addr: SocketAddr,
    pub app: App,
    access_key: Option<AccessKey>,
    setup_token: Option<AccessKey>,
    shutdown: CancellationToken,
    task: JoinHandle<std::io::Result<()>>,
}

impl RunningHost {
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// URL that signs the browser in. The key is in the fragment, which browsers
    /// never send to the server or put into `Referer` headers; the web UI posts
    /// it once and removes it from the address bar.
    pub fn login_url(&self) -> String {
        match &self.access_key {
            Some(key) => format!("{}/#key={}", self.base_url(), key.expose_secret()),
            None => format!("{}/", self.base_url()),
        }
    }

    /// With accounts and none created yet: the link that creates the first
    /// administrator, with the one-time setup token in the fragment.
    pub fn setup_url(&self) -> Option<String> {
        self.setup_token
            .as_ref()
            .map(|token| format!("{}/#setup={}", self.base_url(), token.expose_secret()))
    }

    pub async fn shutdown(self) -> anyhow::Result<()> {
        self.shutdown.cancel();
        self.task.await.context("server task panicked")??;
        Ok(())
    }

    /// Waits until the listener stops (after `shutdown_signal` resolved).
    pub async fn wait(self) -> anyhow::Result<()> {
        self.task.await.context("server task panicked")??;
        Ok(())
    }
}

/// Creates the application with the SQLite catalog, the file system and S3
/// providers and the external media tools.
pub async fn build_app(
    data_dir: &Path,
    folder_policy: FolderPolicy,
    tools_dir: Option<&Path>,
    limits: Limits,
    s3_endpoints: EndpointPolicy,
) -> anyhow::Result<App> {
    let cpus = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    prepare_data_dir(data_dir)?;
    let data_dir = dunce::canonicalize(data_dir)
        .with_context(|| format!("cannot resolve data directory {}", data_dir.display()))?;
    let catalog = SqliteCatalog::open(&data_dir).await?;
    let metadata = MediaMetadataReader::new(MetadataTools::discover(tools_dir));
    let renderer = MediaRenderer::detect(RenderTools::discover(tools_dir)).await;
    // Credentials of S3 roots live beside the catalog, never in it (ADR 0047).
    let s3 = S3Storage::new(S3Options {
        cache_budget_bytes: limits.originals_cache_mb.saturating_mul(1024 * 1024),
        endpoints: s3_endpoints,
        ..S3Options::new(data_dir.join("secrets"), data_dir.join("cache").join("originals"))
    });
    let storage = StorageRouter::new(Arc::new(FilesystemStorage::new())).with_s3(Arc::new(s3));
    let app = App::new(
        Arc::new(catalog),
        Arc::new(storage),
        Arc::new(metadata),
        Arc::new(renderer),
        AppConfig {
            folder_policy,
            cache_dir: data_dir.join("cache"),
            thumbnail_concurrency: limits
                .thumbnail_workers
                .unwrap_or_else(|| cpus.clamp(1, 4))
                .clamp(1, MAX_WORKERS),
            // I/O and subprocess bound; leave headroom for thumbnails and the UI.
            scan_concurrency: limits
                .scan_workers
                .unwrap_or_else(|| cpus.clamp(2, 8))
                .clamp(1, MAX_WORKERS),
            cache_budget_bytes: limits.cache_size_mb.saturating_mul(1024 * 1024),
            upload_dir: Some(data_dir.join("uploads")),
        },
    );
    app.recover().await?;
    // Measures the cache and brings it within the budget, in the background.
    app.check_cache_budget();
    let limits = app.metrics().limits;
    tracing::info!(
        scan_workers = limits.scan_workers,
        thumbnail_workers = limits.thumbnail_workers,
        cache_budget_mb = limits.cache_budget_bytes / (1024 * 1024),
        "resource limits"
    );
    for tool in app.media_tools().await {
        if tool.available {
            tracing::info!(tool = %tool.name, version = tool.version.as_deref().unwrap_or("?"), "media tool found");
        } else {
            tracing::warn!(tool = %tool.name, detail = tool.detail.as_deref().unwrap_or(""), "media tool missing");
        }
    }
    Ok(app)
}

/// Creates the data directory readable by the current user only (Unix: 0700).
/// An existing directory is left as it is, with a warning when other users can
/// read it: it may have been chosen deliberately, and imgstow does not change
/// permissions of folders it did not create.
fn prepare_data_dir(data_dir: &Path) -> anyhow::Result<()> {
    if !data_dir.exists() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(data_dir)
            .with_context(|| format!("cannot create data directory {}", data_dir.display()))?;
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(data_dir)
            .with_context(|| format!("cannot read data directory {}", data_dir.display()))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            tracing::warn!(
                path = %data_dir.display(),
                mode = format!("{:o}", mode & 0o777),
                "other users can access the data directory (catalog and thumbnails); consider chmod 700"
            );
        }
    }
    Ok(())
}

/// Builds the application, binds the listener and starts serving.
pub async fn start(
    options: HostOptions,
    shutdown_signal: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<RunningHost> {
    if !options.bind.ip().is_loopback() {
        bail!(
            "refusing to listen on {}: this version only serves the loopback interface \
             (remote access needs TLS and user accounts, planned for a later milestone)",
            options.bind
        );
    }
    let app = build_app(
        &options.data_dir,
        options.folder_policy,
        options.tools_dir.as_deref(),
        options.limits,
        options.s3_endpoints,
    )
    .await?;
    let listener = tokio::net::TcpListener::bind(options.bind)
        .await
        .with_context(|| format!("cannot listen on {}", options.bind))?;
    let addr = listener.local_addr()?;
    let (security, access_key, setup_token) = match options.auth {
        HostAuth::AccessKey(key) => (SecurityConfig::loopback(addr, key.clone()), Some(key), None),
        HostAuth::Accounts { setup_token } => {
            let setup_token = if app.accounts_need_setup().await? {
                Some(setup_token.unwrap_or_else(AccessKey::generate))
            } else {
                None
            };
            let security = SecurityConfig::loopback(addr, AccessKey::generate())
                .with_accounts(setup_token.clone(), SessionPolicy::default());
            (security, None, setup_token)
        }
    };
    let router = imgstow_api::router(app.clone(), security);

    let shutdown = CancellationToken::new();
    // Periodic reconciliation of folders with automatic rescans (ADR 0026).
    app.spawn_auto_scans(shutdown.clone());
    app.spawn_watchers(shutdown.clone(), imgstow_application::watch::QUIET);
    let stop = shutdown.clone();
    let events = app.clone();
    let task = tokio::spawn(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(async move {
                tokio::select! {
                    () = shutdown_signal => {}
                    () = stop.cancelled() => {}
                }
                // Open event streams never end by themselves.
                events.close_events();
            })
            .await
    });
    tracing::info!(%addr, "listening");
    Ok(RunningHost {
        addr,
        app,
        access_key,
        setup_token,
        shutdown,
        task,
    })
}
