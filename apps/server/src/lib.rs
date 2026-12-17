//! Host wiring shared by the headless server and the desktop app: builds the
//! application with its adapters, binds a loopback listener and serves the API
//! and web UI until shutdown.

use anyhow::{Context, bail};
use imgstow_api::{AccessKey, SecurityConfig};
use imgstow_application::{App, AppConfig, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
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
    pub access_key: AccessKey,
}

/// A running API listener.
pub struct RunningHost {
    pub addr: SocketAddr,
    pub app: App,
    access_key: AccessKey,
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
        format!("{}/#key={}", self.base_url(), self.access_key.expose_secret())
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

/// Creates the application with the SQLite catalog, the file system provider
/// and the external media tools.
pub async fn build_app(data_dir: &Path, folder_policy: FolderPolicy, tools_dir: Option<&Path>) -> anyhow::Result<App> {
    prepare_data_dir(data_dir)?;
    let data_dir = dunce::canonicalize(data_dir)
        .with_context(|| format!("cannot resolve data directory {}", data_dir.display()))?;
    let catalog = SqliteCatalog::open(&data_dir).await?;
    let metadata = MediaMetadataReader::new(MetadataTools::discover(tools_dir));
    let renderer = MediaRenderer::detect(RenderTools::discover(tools_dir)).await;
    let app = App::new(
        Arc::new(catalog),
        Arc::new(FilesystemStorage::new()),
        Arc::new(metadata),
        Arc::new(renderer),
        AppConfig {
            folder_policy,
            cache_dir: data_dir.join("cache"),
            thumbnail_concurrency: std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4)),
            // I/O and subprocess bound; leave headroom for thumbnails and the UI.
            scan_concurrency: std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 8)),
        },
    );
    app.recover().await?;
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
    let app = build_app(&options.data_dir, options.folder_policy, options.tools_dir.as_deref()).await?;
    let listener = tokio::net::TcpListener::bind(options.bind)
        .await
        .with_context(|| format!("cannot listen on {}", options.bind))?;
    let addr = listener.local_addr()?;
    let router = imgstow_api::router(app.clone(), SecurityConfig::loopback(addr, options.access_key.clone()));

    let shutdown = CancellationToken::new();
    let stop = shutdown.clone();
    let events = app.clone();
    let task = tokio::spawn(async move {
        axum::serve(listener, router)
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
        access_key: options.access_key,
        shutdown,
        task,
    })
}
