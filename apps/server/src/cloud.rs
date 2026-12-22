//! The cloud profile (ADR 0064): one process serves many tenants, each at a
//! host name of its own. A tenant is an application of its own, with its
//! catalog in its own PostgreSQL database and role, and its sessions, share
//! links, events, jobs, caches and S3 credentials in its own folder. Requests
//! go to the tenant of their `Host`; nothing is shared between tenants but
//! the process, the media tools and the operator registry.
//!
//! The operator creates, lists, disables and enables tenants. There is no
//! way through imgstow into a tenant's data: a tenant's first administrator
//! signs up with a one-time setup link given at creation.

use crate::{CatalogSource, EndpointPolicy, Limits, build_app};
use anyhow::{Context, bail};
use axum::Router;
use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use imgstow_api::{AccessKey, PublicAddress, SecurityConfig};
use imgstow_application::accounts::SessionPolicy;
use imgstow_application::s3::Secret;
use imgstow_application::{App, FolderPolicy};
use imgstow_catalog::operator::{Operator, Tenant, TenantStatus};
use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// The operator database (environment only: it may hold a password).
pub const OPERATOR_ENV: &str = "IMGSTOW_OPERATOR_DATABASE_URL";

/// How often the registry is read again: new tenants are served, disabled
/// ones stop, within this time.
pub const REFRESH: Duration = Duration::from_secs(15);

/// A tenant's folder below the cloud data directory:
/// - `data/`: cache, uploads, S3 credentials and the lock of the tenant;
/// - `media/`: the folder its libraries may use until provided storage
///   (M6 step 5);
/// - `backups/`: where its administrators may write backups;
/// - `database-password`, `provided-storage.json` (the tenant's provided
///   storage with its key, ADR 0065) and, until the first administrator
///   exists, `setup-token` (all 0600).
pub fn tenant_dir(data_dir: &Path, slug: &str) -> PathBuf {
    data_dir.join("tenants").join(slug)
}

const PASSWORD_FILE: &str = "database-password";
const SETUP_FILE: &str = "setup-token";
const PROVIDED_FILE: &str = "provided-storage.json";

/// Gives a tenant provided storage (operator command, ADR 0065): a prefix of
/// the operator's bucket with a key that reaches only that prefix. Takes
/// effect when the tenant is next opened.
pub fn set_provided_storage(
    data_dir: &Path,
    slug: &str,
    provided: &imgstow_application::s3::ProvidedStorage,
) -> anyhow::Result<()> {
    imgstow_catalog::operator::check_slug(slug)?;
    let dir = tenant_dir(data_dir, slug);
    if !dir.is_dir() {
        bail!("there is no tenant {slug} in {}", data_dir.display());
    }
    provided.check()?;
    let json = serde_json::json!({
        "endpoint": provided.endpoint,
        "region": provided.region,
        "bucket": provided.bucket,
        "prefix": provided.prefix,
        "path_style": provided.path_style,
        "access_key_id": provided.access_key_id,
        "secret_access_key": provided.secret_access_key.expose(),
    });
    write_secret(&dir.join(PROVIDED_FILE), &serde_json::to_string_pretty(&json)?)
}

/// The provided storage of a tenant, if the operator gave it one.
fn provided_storage(dir: &Path) -> anyhow::Result<Option<imgstow_application::s3::ProvidedStorage>> {
    match std::fs::read(dir.join(PROVIDED_FILE)) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice(&bytes).context("provided-storage.json is not valid")?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("cannot read provided-storage.json"),
    }
}

/// Creates a folder readable by the server's user only (Unix: 0700).
fn private_dir(path: &Path) -> anyhow::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(path)
        .with_context(|| format!("cannot create {}", path.display()))
}

/// Writes a secret into a new file readable by the server's user only.
fn write_secret(path: &Path, value: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    file.write_all(value.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

/// A new tenant and its one-time setup link.
pub struct CreatedTenant {
    pub tenant: Tenant,
    /// `https://<host>/#setup=<token>`: whoever opens it first creates the
    /// tenant's first administrator. Shown once.
    pub setup_url: String,
}

/// Creates a tenant (operator command): its database and role, its folder,
/// the catalog's schema and a one-time setup token.
pub async fn create_tenant(
    data_dir: &Path,
    operator: &Operator,
    slug: &str,
    host: &str,
) -> anyhow::Result<CreatedTenant> {
    imgstow_catalog::operator::check_slug(slug)?;
    let dir = tenant_dir(data_dir, slug);
    if dir.exists() {
        bail!(
            "{} exists already; a tenant's folder is never reused (if `tenant create {slug}` was \
             interrupted, remove what it left with `tenant discard {slug}`)",
            dir.display()
        );
    }
    private_dir(&data_dir.join("tenants"))?;
    private_dir(&dir)?;
    let created = match operator.create(slug, host).await {
        Ok(created) => created,
        Err(err) => {
            let _ = std::fs::remove_dir(&dir);
            return Err(err.into());
        }
    };
    let finished = async {
        write_secret(&dir.join(PASSWORD_FILE), created.password.expose())?;
        for sub in ["data", "media", "backups"] {
            private_dir(&dir.join(sub))?;
        }
        // The schema is made now, with the tenant's own role.
        let catalog =
            imgstow_catalog::PostgresCatalog::connect_with(operator.tenant_options(&created.tenant, &created.password))
                .await?;
        catalog.close().await;
        let setup = AccessKey::generate();
        write_secret(&dir.join(SETUP_FILE), setup.expose_secret())?;
        // Served only now, with everything in place.
        let tenant = operator.activate(slug).await?;
        anyhow::Ok((tenant, setup))
    }
    .await;
    match finished {
        Ok((tenant, setup)) => Ok(CreatedTenant {
            setup_url: format!("https://{}/#setup={}", tenant.host, setup.expose_secret()),
            tenant,
        }),
        Err(err) => {
            // Nothing half-made stays: the name can be used again.
            if let Err(cleanup) = discard_tenant(data_dir, operator, slug).await {
                tracing::error!(tenant = slug, error = %format!("{cleanup:#}"), "cannot remove an unfinished tenant");
            }
            Err(err)
        }
    }
}

/// Removes a tenant whose creation did not finish (an error or a crash in
/// `tenant create`): its database, role, entry and folder. A tenant that was
/// ever served is refused.
pub async fn discard_tenant(data_dir: &Path, operator: &Operator, slug: &str) -> anyhow::Result<()> {
    imgstow_catalog::operator::check_slug(slug)?;
    operator.discard(slug).await?;
    let dir = tenant_dir(data_dir, slug);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("cannot remove {}", dir.display()))?;
    }
    Ok(())
}

/// Settings of the cloud host.
#[derive(Debug, Clone)]
pub struct CloudOptions {
    /// Holds a folder per tenant (see [`tenant_dir`]).
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
    /// The reverse proxy that terminates TLS for every tenant host (ADR 0058).
    /// Required unless the server listens on loopback only.
    pub trusted_proxies: Vec<IpAddr>,
    pub tools_dir: Option<PathBuf>,
    pub limits: Limits,
    /// Which S3 endpoints tenants may reach.
    pub s3_endpoints: EndpointPolicy,
    /// Where the reverse proxy asks whether it may get a certificate for a
    /// host (ADR 0067); never reachable through the proxy itself.
    pub tls_ask: Option<SocketAddr>,
    /// Requests per client address, for each tenant (ADR 0071); `None`: not
    /// limited here.
    pub request_limit: Option<crate::RequestLimit>,
}

/// A tenant's quota limits as the registry holds them.
fn limits_of(tenant: &Tenant) -> imgstow_storage_s3::quota::QuotaLimits {
    imgstow_storage_s3::quota::QuotaLimits {
        storage_bytes: tenant.quota_storage_bytes,
        requests_per_day: tenant.quota_requests_per_day,
    }
}

/// A tenant being served.
struct Served {
    tenant: Tenant,
    /// The quota of its provided storage, when it has some (ADR 0066).
    quota: Option<Arc<imgstow_storage_s3::quota::Quota>>,
    app: App,
    router: Router,
    stop: CancellationToken,
}

struct Inner {
    options: CloudOptions,
    operator: Operator,
    addr: SocketAddr,
    /// Active tenants by host, from the last reading of the registry.
    known: RwLock<HashMap<String, Tenant>>,
    /// Tenants opened so far, by host.
    served: RwLock<HashMap<String, Arc<Served>>>,
    /// One tenant is opened at a time.
    opening: tokio::sync::Mutex<()>,
    shutdown: CancellationToken,
}

/// The tenants of a cloud host.
#[derive(Clone)]
pub struct Cloud {
    inner: Arc<Inner>,
}

impl Cloud {
    /// Connects to the registry and reads it; tenants are opened on their
    /// first request. `addr` is the address the host listens on.
    pub async fn new(options: CloudOptions, operator_url: &Secret, addr: SocketAddr) -> anyhow::Result<Self> {
        let operator = Operator::connect(operator_url.expose()).await?;
        let cloud = Self {
            inner: Arc::new(Inner {
                options,
                operator,
                addr,
                known: RwLock::new(HashMap::new()),
                served: RwLock::new(HashMap::new()),
                opening: tokio::sync::Mutex::new(()),
                shutdown: CancellationToken::new(),
            }),
        };
        cloud.refresh().await?;
        Ok(cloud)
    }

    /// The router that hands each request to the tenant of its host.
    pub fn router(&self) -> Router {
        Router::new().fallback(dispatch).with_state(self.clone())
    }

    /// Reads the registry again: new tenants become reachable, tenants that
    /// are no longer active stop being served.
    pub async fn refresh(&self) -> anyhow::Result<()> {
        let tenants = self.inner.operator.list().await?;
        let active: HashMap<String, Tenant> = tenants
            .into_iter()
            .filter(|t| t.status == TenantStatus::Active)
            .map(|t| (t.host.clone(), t))
            .collect();
        let gone: Vec<Arc<Served>> = {
            let mut served = self.inner.served.write().unwrap_or_else(|e| e.into_inner());
            let hosts: Vec<String> = served
                .iter()
                .filter(|(host, s)| active.get(*host).is_none_or(|t| t.id != s.tenant.id))
                .map(|(host, _)| host.clone())
                .collect();
            hosts.iter().filter_map(|h| served.remove(h)).collect()
        };
        // Changed quotas apply at once (ADR 0066).
        for served in self.inner.served.read().unwrap_or_else(|e| e.into_inner()).values() {
            if let (Some(quota), Some(tenant)) = (&served.quota, active.get(&served.tenant.host)) {
                quota.set_limits(limits_of(tenant));
            }
        }
        *self.inner.known.write().unwrap_or_else(|e| e.into_inner()) = active;
        for served in gone {
            tracing::info!(tenant = %served.tenant.slug, "tenant no longer served");
            served.stop.cancel();
            served.app.close().await;
        }
        Ok(())
    }

    /// Reads the registry every [`REFRESH`] until the host stops.
    fn spawn_refresh(&self) {
        let cloud = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = cloud.inner.shutdown.cancelled() => break,
                    () = tokio::time::sleep(REFRESH) => {}
                }
                if let Err(err) = cloud.refresh().await {
                    tracing::warn!(error = %err, "cannot read the tenant registry");
                }
            }
        });
    }

    /// The application of the tenant at `host`, opened if need be; `None` for
    /// a host no active tenant has.
    pub async fn app_for(&self, host: &str) -> anyhow::Result<Option<App>> {
        Ok(self.served_for(host).await?.map(|s| s.app.clone()))
    }

    /// The router of the proxy's certificate questions (ADR 0067).
    pub fn tls_ask_router(&self) -> Router {
        Router::new()
            .route("/tls-ask", axum::routing::get(tls_ask))
            .with_state(self.clone())
    }

    async fn served_for(&self, host: &str) -> anyhow::Result<Option<Arc<Served>>> {
        if let Some(served) = self.inner.served.read().unwrap_or_else(|e| e.into_inner()).get(host) {
            return Ok(Some(served.clone()));
        }
        let Some(tenant) = self
            .inner
            .known
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(host)
            .cloned()
        else {
            return Ok(None);
        };
        let _opening = self.inner.opening.lock().await;
        if let Some(served) = self.inner.served.read().unwrap_or_else(|e| e.into_inner()).get(host) {
            return Ok(Some(served.clone()));
        }
        let served = Arc::new(self.open(tenant).await?);
        self.inner
            .served
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(host.to_owned(), served.clone());
        Ok(Some(served))
    }

    async fn open(&self, tenant: Tenant) -> anyhow::Result<Served> {
        let options = &self.inner.options;
        let dir = tenant_dir(&options.data_dir, &tenant.slug);
        let password = std::fs::read_to_string(dir.join(PASSWORD_FILE))
            .with_context(|| format!("the database password of tenant {} is missing", tenant.slug))?;
        let password = Secret::new(password.trim().to_owned());
        let media = dunce::canonicalize(dir.join("media"))
            .with_context(|| format!("the media folder of tenant {} is missing", tenant.slug))?;
        let provided = provided_storage(&dir)?;
        let quota = match &provided {
            Some(p) => Some(Arc::new(imgstow_storage_s3::quota::Quota::new(
                p.check()?,
                p.bucket.trim().to_owned(),
                &p.prefix,
                limits_of(&tenant),
            ))),
            None => None,
        };
        let app = build_app(
            &dir.join("data"),
            CatalogSource::Postgres {
                options: Box::new(self.inner.operator.tenant_options(&tenant, &password)),
                password,
            },
            provided.map(|storage| crate::Provided {
                storage,
                quota: quota.clone(),
            }),
            FolderPolicy::AllowList(vec![media]),
            options.tools_dir.as_deref(),
            options.limits,
            options.s3_endpoints,
        )
        .await
        .with_context(|| format!("cannot open tenant {}", tenant.slug))?;
        if let Ok(backups) = dunce::canonicalize(dir.join("backups")) {
            app.set_backup_roots(vec![backups]);
        }
        let setup_file = dir.join(SETUP_FILE);
        let setup_token = if app.accounts_need_setup().await? {
            let token = std::fs::read_to_string(&setup_file)
                .with_context(|| format!("tenant {} has no account and no setup token", tenant.slug))?;
            Some(AccessKey::from_secret(&token).map_err(anyhow::Error::msg)?)
        } else {
            // The first administrator exists: the token is spent.
            let _ = std::fs::remove_file(&setup_file);
            None
        };
        let address = PublicAddress::parse(&format!("https://{}", tenant.host)).map_err(anyhow::Error::msg)?;
        let security = SecurityConfig::loopback(self.inner.addr, AccessKey::generate())
            .with_accounts(setup_token, SessionPolicy::default())
            .with_public_address(&address, false, options.trusted_proxies.clone())
            .with_request_limit(options.request_limit);
        let router = imgstow_api::router(app.clone(), security);
        let stop = self.inner.shutdown.child_token();
        app.spawn_auto_scans(stop.clone());
        app.spawn_watchers(stop.clone(), imgstow_application::watch::QUIET);
        tracing::info!(tenant = %tenant.slug, "tenant opened");
        Ok(Served {
            tenant,
            quota,
            app,
            router,
            stop,
        })
    }

    /// Stops serving every tenant.
    pub async fn close(&self) {
        self.inner.shutdown.cancel();
        let served: Vec<Arc<Served>> = self
            .inner
            .served
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, s)| s)
            .collect();
        for s in served {
            s.app.close().await;
        }
        self.inner.operator.close().await;
    }
}

/// The host a request names, lower case, as registered (with a port only
/// when the browser sends one).
fn host_of(request: &Request) -> Option<String> {
    let host = match request.headers().get(header::HOST) {
        Some(value) => value.to_str().ok()?.to_owned(),
        None => request.uri().authority()?.as_str().to_owned(),
    };
    Some(host.trim().to_ascii_lowercase())
}

#[derive(serde::Deserialize)]
struct AskQuery {
    domain: String,
}

/// Answers the reverse proxy's question before it gets a certificate on
/// demand (ADR 0067): 200 for the host of an active tenant, 404 otherwise.
/// Only the registry as last read is consulted, so names tried by strangers
/// cost no database query; a new tenant is known within 15 s.
async fn tls_ask(State(cloud): State<Cloud>, Query(query): Query<AskQuery>) -> StatusCode {
    let domain = query.domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let known = cloud.inner.known.read().unwrap_or_else(|e| e.into_inner());
    let found = known.keys().any(|host| {
        let name = host.rsplit_once(':').map_or(host.as_str(), |(name, _)| name);
        name == domain
    });
    if found { StatusCode::OK } else { StatusCode::NOT_FOUND }
}

/// The same answer for every host without an active tenant: nothing tells
/// whether a tenant exists, is disabled or never did.
fn unknown_host() -> Response {
    (StatusCode::MISDIRECTED_REQUEST, "no imgstow at this address\n").into_response()
}

async fn dispatch(State(cloud): State<Cloud>, request: Request) -> Response {
    let Some(host) = host_of(&request) else {
        return unknown_host();
    };
    match cloud.served_for(&host).await {
        Ok(Some(served)) => match served.router.clone().oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        },
        Ok(None) => unknown_host(),
        Err(err) => {
            tracing::error!(host = %host, error = %format!("{err:#}"), "cannot open the tenant");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Body::from("this address is not available right now\n"),
            )
                .into_response()
        }
    }
}

/// A running cloud host.
pub struct RunningCloud {
    addr: SocketAddr,
    cloud: Cloud,
    stop: CancellationToken,
    task: JoinHandle<std::io::Result<()>>,
}

impl RunningCloud {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn cloud(&self) -> &Cloud {
        &self.cloud
    }

    pub async fn shutdown(self) -> anyhow::Result<()> {
        self.stop.cancel();
        self.wait().await
    }

    pub async fn wait(self) -> anyhow::Result<()> {
        let served = self.task.await.context("server task panicked")?;
        self.cloud.close().await;
        served?;
        Ok(())
    }
}

/// Listens and serves every tenant at its host.
pub async fn start_cloud(
    options: CloudOptions,
    operator_url: &Secret,
    shutdown_signal: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<RunningCloud> {
    if !options.bind.ip().is_loopback() && options.trusted_proxies.is_empty() {
        bail!(
            "refusing to listen on {} without a reverse proxy: tenants are reached over HTTPS through \
             the proxy given with --trusted-proxy",
            options.bind
        );
    }
    private_dir(&options.data_dir)?;
    let listener = tokio::net::TcpListener::bind(options.bind)
        .await
        .with_context(|| format!("cannot listen on {}", options.bind))?;
    let addr = listener.local_addr()?;
    let cloud = Cloud::new(options, operator_url, addr).await?;
    cloud.spawn_refresh();
    let stop = CancellationToken::new();
    let stopped = {
        let stop = stop.clone();
        let cloud = cloud.clone();
        async move {
            tokio::select! {
                () = shutdown_signal => {}
                () = stop.cancelled() => {}
            }
            // Open event streams never end by themselves.
            let served: Vec<Arc<Served>> = cloud
                .inner
                .served
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .cloned()
                .collect();
            for s in served {
                s.app.close_events();
            }
        }
    };
    if let Some(ask) = cloud.inner.options.tls_ask {
        let listener = tokio::net::TcpListener::bind(ask)
            .await
            .with_context(|| format!("cannot listen on {ask} for the proxy's certificate questions"))?;
        let router = cloud.tls_ask_router();
        let stop = stop.clone();
        tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move { stop.cancelled().await })
                .await
        });
        tracing::info!(%ask, "answering certificate questions of the proxy");
    }
    let service = cloud.router().into_make_service_with_connect_info::<SocketAddr>();
    let task = tokio::spawn(async move { axum::serve(listener, service).with_graceful_shutdown(stopped).await });
    tracing::info!(%addr, "cloud host listening");
    Ok(RunningCloud {
        addr,
        cloud,
        stop,
        task,
    })
}
