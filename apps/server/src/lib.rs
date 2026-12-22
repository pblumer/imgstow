//! Host wiring shared by the headless server and the desktop app: builds the
//! application with its adapters, binds a loopback listener and serves the API
//! and web UI until shutdown.

pub mod cloud;
pub mod probe;
pub mod restore;
pub mod tls;

use anyhow::{Context, bail};
use imgstow_api::{AccessKey, SecurityConfig};
pub use imgstow_api::{PublicAddress, RequestLimit};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::storage_router::StorageRouter;
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::{PostgresCatalog, SqliteCatalog};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
pub use imgstow_storage_s3::EndpointPolicy;
use imgstow_storage_s3::{S3Options, S3Storage};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub struct HostOptions {
    /// Catalog and derivative cache. Must be on a local file system.
    pub data_dir: PathBuf,
    /// A loopback address, or with `remote` and accounts any address (ADR 0058).
    pub bind: SocketAddr,
    /// How people reach a server from other machines; `None`: this machine only.
    pub remote: Option<Remote>,
    pub folder_policy: FolderPolicy,
    /// Folders for backups besides the folder policy (canonical; ADR 0061).
    pub backup_roots: Vec<PathBuf>,
    /// Directory with bundled media tools, searched before `PATH`.
    pub tools_dir: Option<PathBuf>,
    pub auth: HostAuth,
    pub limits: Limits,
    /// Which S3 endpoints storage roots may reach (ADR 0047).
    pub s3_endpoints: EndpointPolicy,
    /// The catalog in a PostgreSQL database instead of SQLite in the data
    /// directory (ADR 0063). A secret: it may hold a password.
    pub database_url: Option<imgstow_application::s3::Secret>,
}

/// Remote mode (ADR 0058): the HTTPS address people use, served either with
/// built-in TLS or behind a reverse proxy that terminates TLS.
#[derive(Debug, Clone)]
pub struct Remote {
    pub public_address: PublicAddress,
    /// PEM certificate chain and private key for built-in TLS.
    pub tls: Option<TlsFiles>,
    /// Addresses of reverse proxies whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<IpAddr>,
    /// Requests per client address (ADR 0071); `None`: not limited here.
    pub request_limit: Option<RequestLimit>,
}

#[derive(Debug, Clone)]
pub struct TlsFiles {
    pub cert: PathBuf,
    pub key: PathBuf,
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
    /// Built-in TLS is on.
    tls: bool,
    public_address: Option<PublicAddress>,
    pub app: App,
    access_key: Option<AccessKey>,
    setup_token: Option<AccessKey>,
    shutdown: CancellationToken,
    task: JoinHandle<std::io::Result<()>>,
}

impl RunningHost {
    /// The local address of the listener.
    pub fn base_url(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}", self.addr)
    }

    /// Where people open the server: the public address, if there is one.
    pub fn public_url(&self) -> String {
        self.public_address
            .as_ref()
            .map_or_else(|| self.base_url(), PublicAddress::origin)
    }

    /// URL that signs the browser in. The key is in the fragment, which browsers
    /// never send to the server or put into `Referer` headers; the web UI posts
    /// it once and removes it from the address bar.
    pub fn login_url(&self) -> String {
        match &self.access_key {
            Some(key) => format!("{}/#key={}", self.base_url(), key.expose_secret()),
            None => format!("{}/", self.public_url()),
        }
    }

    /// With accounts and none created yet: the link that creates the first
    /// administrator, with the one-time setup token in the fragment.
    pub fn setup_url(&self) -> Option<String> {
        self.setup_token
            .as_ref()
            .map(|token| format!("{}/#setup={}", self.public_url(), token.expose_secret()))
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

/// Where an application's catalog lives.
pub enum CatalogSource<'a> {
    /// SQLite in the data directory.
    Sqlite,
    /// PostgreSQL at a connection string (ADR 0063).
    PostgresUrl(&'a imgstow_application::s3::Secret),
    /// PostgreSQL with prepared options and their password (a tenant, ADR 0064).
    Postgres {
        options: Box<imgstow_catalog::postgres::PgConnectOptions>,
        password: imgstow_application::s3::Secret,
    },
}

/// Storage the operator provides to a tenant, with its quota (ADR 0065, 0066).
pub struct Provided {
    pub storage: imgstow_application::s3::ProvidedStorage,
    pub quota: Option<Arc<imgstow_storage_s3::quota::Quota>>,
}

/// Creates the application with the catalog, the file system and S3
/// providers and the external media tools.
pub async fn build_app(
    data_dir: &Path,
    source: CatalogSource<'_>,
    provided: Option<Provided>,
    folder_policy: FolderPolicy,
    tools_dir: Option<&Path>,
    limits: Limits,
    s3_endpoints: EndpointPolicy,
) -> anyhow::Result<App> {
    let cpus = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    prepare_data_dir(data_dir)?;
    let data_dir = dunce::canonicalize(data_dir)
        .with_context(|| format!("cannot resolve data directory {}", data_dir.display()))?;
    let catalog: Arc<dyn imgstow_application::ports::CatalogRepository> = match source {
        CatalogSource::PostgresUrl(url) => Arc::new(PostgresCatalog::open(url.expose(), &data_dir).await?),
        CatalogSource::Postgres { options, password } => {
            Arc::new(PostgresCatalog::open_with(*options, Some(password), &data_dir).await?)
        }
        CatalogSource::Sqlite => Arc::new(SqliteCatalog::open(&data_dir).await?),
    };
    let metadata = MediaMetadataReader::new(MetadataTools::discover(tools_dir));
    let renderer = MediaRenderer::detect(RenderTools::discover(tools_dir)).await;
    // Credentials of S3 roots live beside the catalog, never in it (ADR 0047).
    let trusted_endpoints = match &provided {
        Some(p) => p.storage.check()?.into_iter().collect(),
        None => Vec::new(),
    };
    let quota = provided.as_ref().and_then(|p| p.quota.clone());
    let s3 = Arc::new(S3Storage::new(S3Options {
        cache_budget_bytes: limits.originals_cache_mb.saturating_mul(1024 * 1024),
        endpoints: s3_endpoints,
        trusted_endpoints,
        quota: quota.clone(),
        ..S3Options::new(data_dir.join("secrets"), data_dir.join("cache").join("originals"))
    }));
    let storage = StorageRouter::new(Arc::new(FilesystemStorage::new())).with_s3(s3.clone());
    let app = App::new(
        catalog,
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
    if let Some(provided) = provided {
        if provided.quota.is_some() {
            spawn_quota_measurement(&s3, &provided.storage)?;
        }
        app.set_provided_storage(provided.storage);
    }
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

/// How often the bytes of a tenant's provided storage are measured again.
const QUOTA_MEASUREMENT: std::time::Duration = std::time::Duration::from_secs(3600);

/// Measures the provided storage now and every hour while the application
/// lives (ADR 0066); a failed measurement is tried again an hour later.
fn spawn_quota_measurement(
    s3: &Arc<S3Storage>,
    provided: &imgstow_application::s3::ProvidedStorage,
) -> anyhow::Result<()> {
    let (connection, credentials) = provided.connection()?;
    let weak = Arc::downgrade(s3);
    tokio::spawn(async move {
        loop {
            let Some(s3) = weak.upgrade() else { break };
            match s3.measure_quota(&connection, &credentials).await {
                Ok(bytes) => tracing::debug!(bytes, "provided storage measured"),
                Err(err) => tracing::warn!(error = %err, "cannot measure the provided storage"),
            }
            drop(s3);
            tokio::time::sleep(QUOTA_MEASUREMENT).await;
        }
    });
    Ok(())
}

/// Creates the data directory readable by the current user only (Unix: 0700).
/// An existing directory is left as it is, with a warning when other users can
/// read it: it may have been chosen deliberately, and imgstow does not change
/// permissions of folders it did not create.
pub(crate) fn prepare_data_dir(data_dir: &Path) -> anyhow::Result<()> {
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

/// Remote mode needs accounts and HTTPS (ADR 0058): any address other than
/// loopback only with a public HTTPS address and either built-in TLS or a
/// trusted reverse proxy.
fn check_remote(options: &HostOptions) -> anyhow::Result<()> {
    let accounts = matches!(options.auth, HostAuth::Accounts { .. });
    match &options.remote {
        Some(_) if !accounts => bail!("remote access needs user accounts"),
        Some(remote)
            if remote.tls.is_none() && remote.trusted_proxies.is_empty() && !options.bind.ip().is_loopback() =>
        {
            bail!(
                "refusing to listen on {} without TLS: give --tls-cert and --tls-key, \
                 or --trusted-proxy for a reverse proxy that serves {}",
                options.bind,
                remote.public_address.origin()
            )
        }
        Some(_) => Ok(()),
        None if options.bind.ip().is_loopback() => Ok(()),
        None => bail!(
            "refusing to listen on {}: other machines reach the server only through its HTTPS \
             address; give --public-url with --tls-cert and --tls-key, or with --trusted-proxy",
            options.bind
        ),
    }
}

/// Builds the application, binds the listener and starts serving.
pub async fn start(
    options: HostOptions,
    shutdown_signal: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<RunningHost> {
    check_remote(&options)?;
    let tls = match options.remote.as_ref().and_then(|r| r.tls.as_ref()) {
        Some(files) => Some(tls::load_config(&files.cert, &files.key)?),
        None => None,
    };
    let app = build_app(
        &options.data_dir,
        options
            .database_url
            .as_ref()
            .map_or(CatalogSource::Sqlite, CatalogSource::PostgresUrl),
        None,
        options.folder_policy,
        options.tools_dir.as_deref(),
        options.limits,
        options.s3_endpoints,
    )
    .await?;
    app.set_backup_roots(options.backup_roots);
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
            let mut security = SecurityConfig::loopback(addr, AccessKey::generate())
                .with_accounts(setup_token.clone(), SessionPolicy::default());
            if let Some(remote) = &options.remote {
                security = security
                    .with_public_address(&remote.public_address, tls.is_some(), remote.trusted_proxies.clone())
                    .with_request_limit(remote.request_limit);
            }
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
    let stopped = async move {
        tokio::select! {
            () = shutdown_signal => {}
            () = stop.cancelled() => {}
        }
        // Open event streams never end by themselves.
        events.close_events();
    };
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    let has_tls = tls.is_some();
    let task = match tls {
        Some(config) => {
            use axum::serve::ListenerExt;
            let listener = tls::TlsListener::new(listener, config)?.tap_io(|_| {});
            tokio::spawn(async move { axum::serve(listener, service).with_graceful_shutdown(stopped).await })
        }
        None => tokio::spawn(async move { axum::serve(listener, service).with_graceful_shutdown(stopped).await }),
    };
    tracing::info!(%addr, tls = has_tls, "listening");
    Ok(RunningHost {
        addr,
        tls: has_tls,
        public_address: options.remote.map(|r| r.public_address),
        app,
        access_key,
        setup_token,
        shutdown,
        task,
    })
}
