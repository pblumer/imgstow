//! `imgstow-server`: headless imgstow for a PC or home server.

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::{HostAuth, HostOptions, Limits, PublicAddress, Remote, TlsFiles, start};
use std::net::SocketAddr;

const DEFAULT_REQUEST_LIMIT: u32 = imgstow_server::RequestLimit::DEFAULT.per_minute;

/// The limit per client address; 0 turns it off.
fn limit_of(per_minute: u32) -> Option<imgstow_server::RequestLimit> {
    (per_minute > 0).then(|| imgstow_server::RequestLimit::per_minute(per_minute))
}
use std::path::PathBuf;

/// Access keys of earlier versions; the server now signs in with accounts.
const KEY_ENV: &str = "IMGSTOW_ACCESS_KEY";
/// Optional setup token for the first administrator (for example in a container).
const SETUP_ENV: &str = "IMGSTOW_SETUP_TOKEN";
/// The catalog in PostgreSQL (ADR 0063): `postgres://user:password@host/database`.
/// Only from the environment, never from the command line, where other local
/// users could read the password in the process list.
const DATABASE_ENV: &str = "IMGSTOW_DATABASE_URL";

/// The PostgreSQL connection string from the environment, if set.
fn database_url() -> Option<imgstow_application::s3::Secret> {
    std::env::var(DATABASE_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(imgstow_application::s3::Secret::new)
}

/// Headless imgstow: serves the web interface and the API on the loopback interface.
#[derive(Debug, Parser)]
#[command(version, args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    /// Directory for the catalog and the thumbnail cache (local disk, not a network share).
    /// With IMGSTOW_DATABASE_URL in the environment the catalog is in PostgreSQL instead
    /// (ADR 0063); the directory keeps the cache and the S3 credentials.
    #[arg(long, env = "IMGSTOW_DATA_DIR", required = true)]
    data_dir: Option<PathBuf>,

    /// Address to listen on. Other than loopback only with --public-url and either
    /// --tls-cert/--tls-key or --trusted-proxy (ADR 0058).
    #[arg(long, env = "IMGSTOW_BIND", default_value = "127.0.0.1:8787")]
    bind: SocketAddr,

    /// The HTTPS address people open, e.g. https://photos.example (remote mode).
    #[arg(long, env = "IMGSTOW_PUBLIC_URL")]
    public_url: Option<String>,

    /// PEM certificate chain for built-in TLS (with --tls-key and --public-url).
    #[arg(long, env = "IMGSTOW_TLS_CERT", requires_all = ["tls_key", "public_url"])]
    tls_cert: Option<PathBuf>,

    /// PEM private key for built-in TLS.
    #[arg(long, env = "IMGSTOW_TLS_KEY", requires = "tls_cert")]
    tls_key: Option<PathBuf>,

    /// Address of a reverse proxy that terminates TLS for --public-url; its
    /// X-Forwarded-For is believed. Repeat for several proxies.
    #[arg(
        long = "trusted-proxy",
        env = "IMGSTOW_TRUSTED_PROXIES",
        value_delimiter = ',',
        requires = "public_url"
    )]
    trusted_proxies: Vec<std::net::IpAddr>,

    /// Requests one client address may make per minute, a third of them at
    /// once (ADR 0071); 0 leaves limiting to the reverse proxy. Only for
    /// clients on other machines.
    #[arg(long, env = "IMGSTOW_REQUEST_LIMIT", default_value_t = DEFAULT_REQUEST_LIMIT)]
    request_limit: u32,

    /// Folder below which libraries may reference media. Repeat for several folders.
    #[arg(long = "media-root", required = true)]
    media_roots: Vec<PathBuf>,

    /// Folder for backups of the catalog (ADR 0061), besides the media roots. Repeat for several folders.
    #[arg(long = "backup-root", env = "IMGSTOW_BACKUP_ROOT", value_delimiter = ',')]
    backup_roots: Vec<PathBuf>,

    /// Directory with bundled media tools (vipsthumbnail, vipsheader, ffmpeg, ffprobe),
    /// searched before PATH.
    #[arg(long, env = "IMGSTOW_TOOLS_DIR")]
    tools_dir: Option<PathBuf>,

    /// Files a scan or import processes at the same time (default: from the CPU count, 2–8).
    #[arg(long, env = "IMGSTOW_SCAN_WORKERS", value_parser = clap::value_parser!(u16).range(1..=64))]
    scan_workers: Option<u16>,

    /// Thumbnails rendered at the same time (default: from the CPU count, 1–4).
    #[arg(long, env = "IMGSTOW_THUMBNAIL_WORKERS", value_parser = clap::value_parser!(u16).range(1..=64))]
    thumbnail_workers: Option<u16>,

    /// Size in MiB the thumbnail cache is kept below, least recently used first (0: no limit).
    #[arg(long, env = "IMGSTOW_CACHE_SIZE_MB", default_value_t = imgstow_server::DEFAULT_CACHE_SIZE_MB)]
    cache_size_mb: u64,

    /// Size in MiB the cache of originals downloaded from S3 storage is kept below.
    #[arg(long, env = "IMGSTOW_ORIGINALS_CACHE_MB", default_value_t = imgstow_server::DEFAULT_ORIGINALS_CACHE_MB)]
    originals_cache_mb: u64,

    /// Refuse S3 endpoints on this machine and in private networks (for shared installations).
    #[arg(long, env = "IMGSTOW_S3_PUBLIC_ENDPOINTS_ONLY")]
    s3_public_endpoints_only: bool,

    /// Allow plain http:// S3 endpoints in the local network (credentials and photos travel unencrypted).
    #[arg(long, env = "IMGSTOW_S3_ALLOW_HTTP")]
    s3_allow_http: bool,
}

/// Backups (ADR 0061) and the PostgreSQL catalog (ADR 0063); without a command the server runs.
#[derive(Debug, Subcommand)]
enum Command {
    /// Creates the empty PostgreSQL database named in IMGSTOW_DATABASE_URL, sorting text by
    /// bytes as the catalog needs; the role must be allowed to create databases.
    CreateDatabase,
    /// Serves the tenants of the operator database in IMGSTOW_OPERATOR_DATABASE_URL, each at
    /// its own host name, behind a reverse proxy that terminates TLS (ADR 0064).
    Cloud {
        /// Directory with a folder per tenant (cache, uploads, credentials, media).
        #[arg(long, env = "IMGSTOW_DATA_DIR")]
        data_dir: PathBuf,
        /// Address to listen on; other than loopback only with --trusted-proxy.
        #[arg(long, env = "IMGSTOW_BIND", default_value = "127.0.0.1:8787")]
        bind: SocketAddr,
        /// Address of the reverse proxy that serves the tenants' HTTPS addresses.
        #[arg(long = "trusted-proxy", env = "IMGSTOW_TRUSTED_PROXIES", value_delimiter = ',')]
        trusted_proxies: Vec<std::net::IpAddr>,
        /// Requests one client address may make per minute, a third of them at
        /// once (ADR 0071); 0 leaves limiting to the reverse proxy. Only for
        /// clients on other machines.
        #[arg(long, env = "IMGSTOW_REQUEST_LIMIT", default_value_t = DEFAULT_REQUEST_LIMIT)]
        request_limit: u32,
        /// Directory with bundled media tools, searched before PATH.
        #[arg(long, env = "IMGSTOW_TOOLS_DIR")]
        tools_dir: Option<PathBuf>,
        /// Address where the reverse proxy asks before getting a certificate for a host
        /// (GET /tls-ask?domain=…, ADR 0067). Do not route it through the proxy.
        #[arg(long, env = "IMGSTOW_TLS_ASK_BIND")]
        tls_ask: Option<SocketAddr>,
    },
    /// Manages the tenants of the cloud profile (ADR 0064) in IMGSTOW_OPERATOR_DATABASE_URL.
    Tenant {
        /// The cloud data directory (as for `cloud`).
        #[arg(long, env = "IMGSTOW_DATA_DIR")]
        data_dir: PathBuf,
        #[command(subcommand)]
        action: TenantAction,
    },
    /// Checks a backup folder (manifest, SHA-256, integrity, rows) without changing anything.
    CheckBackup {
        /// The backup folder (imgstow-backup-…).
        backup: PathBuf,
    },
    /// Restores a backup into a new, empty data directory (SQLite), or into the empty
    /// database of IMGSTOW_DATABASE_URL (a backup from PostgreSQL). Stop the server first.
    Restore {
        /// The backup folder (imgstow-backup-…).
        backup: PathBuf,
        /// The new data directory; must not hold a catalog yet (SQLite backups).
        #[arg(long, env = "IMGSTOW_DATA_DIR")]
        data_dir: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum TenantAction {
    /// Creates a tenant with its own database and role, and prints its one-time setup link.
    Create {
        /// Short name: 2 to 31 lower-case letters, digits and hyphens.
        slug: String,
        /// The host name the tenant is reached at, e.g. familie-muster.photos.example.
        #[arg(long)]
        host: String,
    },
    /// Lists the tenants.
    List,
    /// Stops serving a tenant (within a few seconds); its data is kept.
    Disable { slug: String },
    /// Serves a disabled tenant again.
    Enable { slug: String },
    /// Removes a tenant whose creation did not finish (status `creating`): its database,
    /// role, entry and folder. Refused for any tenant that was ever served.
    Discard { slug: String },
    /// Sets the quotas of a tenant's provided storage (ADR 0066); they apply within 15 s.
    Quota {
        slug: String,
        /// Megabytes (10^6 bytes) the tenant may keep, or `none`.
        #[arg(long, value_parser = parse_quota)]
        storage_mb: Option<QuotaArg>,
        /// Requests per day (UTC) to its provided storage, or `none`.
        #[arg(long, value_parser = parse_quota)]
        requests_per_day: Option<QuotaArg>,
    },
    /// Gives a tenant provided storage (ADR 0065): a prefix of your bucket, with a key that
    /// reaches only that prefix, from IMGSTOW_TENANT_S3_ACCESS_KEY_ID and
    /// IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY. Takes effect when the tenant is next opened.
    Storage {
        slug: String,
        /// The storage service, e.g. https://s3.example.ch; empty for AWS.
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long, default_value = "")]
        region: String,
        #[arg(long)]
        bucket: String,
        /// The tenant's prefix in the bucket, e.g. tenants/familie-muster.
        #[arg(long)]
        prefix: String,
        /// Path-style addressing (default: on with --endpoint).
        #[arg(long)]
        path_style: Option<bool>,
    },
}

/// A quota on the command line: a number, or `none` (unlimited).
#[derive(Debug, Clone, Copy)]
struct QuotaArg(Option<u64>);

fn parse_quota(value: &str) -> Result<QuotaArg, String> {
    match value.trim() {
        "none" | "unlimited" => Ok(QuotaArg(None)),
        n => n
            .parse::<u64>()
            .map(|n| QuotaArg(Some(n)))
            .map_err(|_| format!("{value:?} is neither a number nor `none`")),
    }
}

/// The key of a tenant's provided storage (environment only).
const TENANT_KEY_ENV: &str = "IMGSTOW_TENANT_S3_ACCESS_KEY_ID";
const TENANT_SECRET_ENV: &str = "IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY";

/// The operator database's connection string from the environment.
fn operator_url() -> anyhow::Result<imgstow_application::s3::Secret> {
    std::env::var(imgstow_server::cloud::OPERATOR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(imgstow_application::s3::Secret::new)
        .with_context(|| format!("{} is not set", imgstow_server::cloud::OPERATOR_ENV))
}

async fn run_tenant(data_dir: &std::path::Path, action: TenantAction) -> anyhow::Result<()> {
    use imgstow_catalog::operator::{Operator, TenantStatus};
    let operator = Operator::connect(operator_url()?.expose()).await?;
    let result = async {
        match action {
            TenantAction::Create { slug, host } => {
                let created = imgstow_server::cloud::create_tenant(data_dir, &operator, &slug, &host).await?;
                println!(
                    "Created tenant {} at https://{}.",
                    created.tenant.slug, created.tenant.host
                );
                println!(
                    "Give this one-time link to the tenant's first administrator, through a channel you trust \
                     (it is not shown again):"
                );
                println!("{}", created.setup_url);
            }
            TenantAction::List => {
                let show = |q: Option<u64>, unit: u64| q.map_or_else(|| "-".to_owned(), |n| (n / unit).to_string());
                println!("slug\thost\tstatus\tcreated\tstorage MB\trequests/day");
                for t in operator.list().await? {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        t.slug,
                        t.host,
                        t.status.as_str(),
                        t.created_at,
                        show(t.quota_storage_bytes, 1_000_000),
                        show(t.quota_requests_per_day, 1)
                    );
                }
            }
            TenantAction::Disable { slug } => {
                let t = operator.set_status(&slug, TenantStatus::Disabled).await?;
                println!("Tenant {} is disabled; its data is kept.", t.slug);
            }
            TenantAction::Enable { slug } => {
                let t = operator.set_status(&slug, TenantStatus::Active).await?;
                println!("Tenant {} is served again.", t.slug);
            }
            TenantAction::Discard { slug } => {
                imgstow_server::cloud::discard_tenant(data_dir, &operator, &slug).await?;
                println!("The unfinished tenant {slug} is removed; the name can be used again.");
            }
            TenantAction::Quota {
                slug,
                storage_mb,
                requests_per_day,
            } => {
                let storage = storage_mb.map(|q| q.0.map(|mb| mb.saturating_mul(1_000_000)));
                let t = operator
                    .set_quota(&slug, storage, requests_per_day.map(|q| q.0))
                    .await?;
                println!(
                    "Tenant {}: storage {}, requests per day {}.",
                    t.slug,
                    t.quota_storage_bytes
                        .map_or_else(|| "unlimited".to_owned(), |b| format!("{} MB", b / 1_000_000)),
                    t.quota_requests_per_day
                        .map_or_else(|| "unlimited".to_owned(), |n| n.to_string())
                );
            }
            TenantAction::Storage {
                slug,
                endpoint,
                region,
                bucket,
                prefix,
                path_style,
            } => {
                operator.find(&slug).await?;
                let provided = imgstow_application::s3::ProvidedStorage {
                    endpoint,
                    region,
                    bucket,
                    prefix,
                    path_style,
                    access_key_id: std::env::var(TENANT_KEY_ENV)
                        .with_context(|| format!("{TENANT_KEY_ENV} is not set"))?,
                    secret_access_key: imgstow_application::s3::Secret::new(
                        std::env::var(TENANT_SECRET_ENV).with_context(|| format!("{TENANT_SECRET_ENV} is not set"))?,
                    ),
                };
                imgstow_server::cloud::set_provided_storage(data_dir, &slug, &provided)?;
                println!(
                    "Tenant {slug} gets storage in {}/{}; it takes effect when the tenant is next opened \
                     (disable and enable it, or restart the cloud host).",
                    provided.bucket,
                    provided.prefix.trim_matches('/')
                );
            }
        }
        anyhow::Ok(())
    }
    .await;
    operator.close().await;
    result
}

/// A time as RFC 3339, for people reading the output.
fn rfc3339(time: time::OffsetDateTime) -> String {
    time.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| time.to_string())
}

/// Runs a backup command and prints what it found.
async fn run_command(command: Command) -> anyhow::Result<()> {
    match command {
        Command::CheckBackup { backup } => {
            let checked = imgstow_server::restore::check_backup(&backup).await?;
            let m = &checked.manifest;
            println!(
                "Backup of imgstow {} from {} is sound: catalog {} bytes, SHA-256 {}, schema {}, {} tables with {} rows.",
                m.imgstow_version,
                rfc3339(m.created_at),
                m.catalog.size,
                m.catalog.sha256,
                m.schema_version,
                m.tables.len(),
                m.tables.values().sum::<u64>()
            );
        }
        Command::Cloud {
            data_dir,
            bind,
            trusted_proxies,
            tools_dir,
            tls_ask,
            request_limit,
        } => {
            let host = imgstow_server::cloud::start_cloud(
                imgstow_server::cloud::CloudOptions {
                    data_dir,
                    bind,
                    trusted_proxies,
                    tools_dir,
                    limits: imgstow_server::Limits::default(),
                    // Tenants reach only public HTTPS endpoints (DEP-04).
                    s3_endpoints: imgstow_server::EndpointPolicy {
                        allow_private: false,
                        allow_http: false,
                    },
                    tls_ask,
                    request_limit: limit_of(request_limit),
                },
                &operator_url()?,
                shutdown_signal(),
            )
            .await?;
            println!(
                "imgstow cloud host {} listening on {}",
                env!("CARGO_PKG_VERSION"),
                host.addr()
            );
            host.wait().await?;
        }
        Command::Tenant { data_dir, action } => run_tenant(&data_dir, action).await?,
        Command::CreateDatabase => {
            let url = database_url().with_context(|| format!("{DATABASE_ENV} is not set"))?;
            let name = imgstow_server::restore::create_database(&url).await?;
            println!("Created the empty catalog database {name}.");
        }
        Command::Restore { backup, data_dir } => {
            let (report, place) = match imgstow_server::restore::backup_database(&backup)? {
                imgstow_server::restore::BackupDatabase::Postgres => {
                    let url = database_url().with_context(|| {
                        format!("a backup from PostgreSQL is restored into the database of {DATABASE_ENV}")
                    })?;
                    let report = imgstow_server::restore::restore_postgres(&backup, &url).await?;
                    (report, "the PostgreSQL database".to_owned())
                }
                imgstow_server::restore::BackupDatabase::Sqlite => {
                    let data_dir = data_dir.context("--data-dir is required for a backup from SQLite")?;
                    let report = imgstow_server::restore::restore(&backup, &data_dir).await?;
                    (report, data_dir.display().to_string())
                }
            };
            println!(
                "Restored the backup of {} into {}: schema {} (backup {}), {} tables, every row count matches.",
                rfc3339(report.manifest.created_at),
                place,
                report.schema_version,
                report.manifest.schema_version,
                report.tables.len()
            );
            println!(
                "Sessions ended: {}. Enter the credentials of S3 storages again in their rules; thumbnails are made again.",
                report.sessions_ended
            );
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    let mut args = Args::parse();
    if let Some(command) = args.command.take() {
        return run_command(command).await;
    }

    let mut media_roots = Vec::new();
    for root in &args.media_roots {
        let canonical =
            dunce::canonicalize(root).with_context(|| format!("media root {} does not exist", root.display()))?;
        if !canonical.is_dir() {
            bail!("media root {} is not a folder", root.display());
        }
        media_roots.push(canonical);
    }
    let mut backup_roots = Vec::new();
    for root in &args.backup_roots {
        let canonical =
            dunce::canonicalize(root).with_context(|| format!("backup root {} does not exist", root.display()))?;
        if !canonical.is_dir() {
            bail!("backup root {} is not a folder", root.display());
        }
        backup_roots.push(canonical);
    }

    if std::env::var_os(KEY_ENV).is_some() {
        tracing::warn!("{KEY_ENV} is no longer used: the server signs in with accounts (ADR 0054)");
    }
    // The token is read from the environment, never from the command line,
    // where other local users could see it in the process list.
    let (setup_token, token_from_env) = match std::env::var(SETUP_ENV) {
        Ok(value) => (
            Some(AccessKey::from_secret(&value).map_err(|e| anyhow::anyhow!("{SETUP_ENV}: {e}"))?),
            true,
        ),
        Err(_) => (None, false),
    };

    let remote = match &args.public_url {
        Some(url) => Some(Remote {
            public_address: PublicAddress::parse(url).map_err(anyhow::Error::msg)?,
            tls: args
                .tls_cert
                .clone()
                .zip(args.tls_key.clone())
                .map(|(cert, key)| TlsFiles { cert, key }),
            trusted_proxies: args.trusted_proxies.clone(),
            request_limit: limit_of(args.request_limit),
        }),
        None => None,
    };
    let host = start(
        HostOptions {
            data_dir: args.data_dir.context("--data-dir is required")?,
            bind: args.bind,
            remote,
            folder_policy: FolderPolicy::AllowList(media_roots),
            backup_roots,
            tools_dir: args.tools_dir,
            auth: HostAuth::Accounts { setup_token },
            limits: Limits {
                scan_workers: args.scan_workers.map(usize::from),
                thumbnail_workers: args.thumbnail_workers.map(usize::from),
                cache_size_mb: args.cache_size_mb,
                originals_cache_mb: args.originals_cache_mb,
            },
            s3_endpoints: imgstow_server::EndpointPolicy {
                allow_private: !args.s3_public_endpoints_only,
                allow_http: args.s3_allow_http,
            },
            database_url: database_url(),
        },
        shutdown_signal(),
    )
    .await?;

    // The sign-in link goes to stdout only, not into the log.
    println!(
        "imgstow server {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        host.base_url()
    );
    match host.setup_url() {
        Some(_) if token_from_env => {
            println!("No account yet: create the first administrator with the setup token from {SETUP_ENV}.");
        }
        Some(url) => {
            println!(
                "No account yet. Open this link to create the first administrator \
                 (it contains a one-time setup token; do not share it):"
            );
            println!("{url}");
        }
        None => println!("Sign in at {}", host.login_url()),
    }
    host.wait().await
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_command_line_is_consistent() {
        Args::command().debug_assert();
    }

    #[test]
    fn quotas_parse_as_numbers_or_none() {
        let args = Args::try_parse_from([
            "imgstow-server",
            "tenant",
            "--data-dir",
            "/tmp/x",
            "quota",
            "anna",
            "--storage-mb",
            "50",
            "--requests-per-day",
            "none",
        ])
        .unwrap();
        let Some(Command::Tenant {
            action:
                TenantAction::Quota {
                    storage_mb,
                    requests_per_day,
                    ..
                },
            ..
        }) = args.command
        else {
            panic!("not a quota command");
        };
        assert_eq!(storage_mb.map(|q| q.0), Some(Some(50)));
        assert_eq!(requests_per_day.map(|q| q.0), Some(None));
        assert!(
            Args::try_parse_from([
                "imgstow-server",
                "tenant",
                "--data-dir",
                "/x",
                "quota",
                "a",
                "--storage-mb",
                "lots"
            ])
            .is_err()
        );
    }
}
