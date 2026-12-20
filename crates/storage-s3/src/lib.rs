//! S3 and S3-compatible object storage for imgstow (STO-02, ADR 0047).
//!
//! A bucket or a prefix of it is cataloged read-only: listed page by page,
//! read with streaming downloads and range requests. An object's key is not a
//! local path: the relative path of a medium is the key without the root's
//! prefix. External tools (libvips, FFmpeg) need a local file, so originals
//! are downloaded into a bounded cache, checked against the object's size and
//! ETag before reuse. The ETag is never taken for a content hash; SHA-256 is
//! computed from the bytes.
//!
//! Every connection goes through [`EndpointPolicy`]; credentials come from
//! [`SecretFiles`] and are never logged.

pub mod endpoint;
pub mod secrets;
#[cfg(feature = "test-server")]
pub mod testing;

pub use endpoint::EndpointPolicy;
pub use secrets::SecretFiles;

use async_trait::async_trait;
use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region, RequestChecksumCalculation};
use aws_sdk_s3::error::{ProvideErrorMetadata, SdkError};
use aws_smithy_http_client::tls;
use imgstow_application::model::{FileDeletion, SidecarFile, StorageRoot};
use imgstow_application::ports::{
    DiscoveredFile, ExportFileSum, ExportWrite, RootMarker, ScanEvent, StorageCapabilities, StorageProvider,
};
use imgstow_application::s3::{S3Connection, S3Credentials};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AccessMode, MediaFormat, RelativeMediaPath, StorageRootId};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use time::OffsetDateTime;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

/// Settings of the S3 provider.
#[derive(Debug, Clone)]
pub struct S3Options {
    /// Folder of the credential files (inside the data directory).
    pub secrets_dir: PathBuf,
    /// Folder of downloaded originals (inside the cache directory).
    pub cache_dir: PathBuf,
    /// The originals cache is trimmed to this size, least recently used
    /// first; a single larger original is still downloaded.
    pub cache_budget_bytes: u64,
    pub endpoints: EndpointPolicy,
    /// Objects per listing request (1–1000; S3's maximum is 1000).
    pub list_page_size: i32,
}

impl S3Options {
    pub fn new(secrets_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self {
            secrets_dir,
            cache_dir,
            cache_budget_bytes: 2 << 30,
            endpoints: EndpointPolicy::default(),
            list_page_size: 1000,
        }
    }
}

/// Requests and downloaded bytes since start (STO-03: measured, not
/// estimated).
#[derive(Debug, Default)]
pub struct Usage {
    pub requests: AtomicU64,
    pub bytes_downloaded: AtomicU64,
}

/// The S3 storage provider.
pub struct S3Storage {
    options: S3Options,
    secrets: SecretFiles,
    clients: Mutex<HashMap<String, Client>>,
    usage: Usage,
    trim: tokio::sync::Mutex<()>,
}

impl S3Storage {
    pub fn new(options: S3Options) -> Self {
        Self {
            secrets: SecretFiles::new(options.secrets_dir.clone()),
            options,
            clients: Mutex::new(HashMap::new()),
            usage: Usage::default(),
            trim: tokio::sync::Mutex::new(()),
        }
    }

    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    fn count(&self) {
        self.usage.requests.fetch_add(1, Ordering::Relaxed);
    }

    fn build_client(&self, connection: &S3Connection, credentials: &S3Credentials) -> AppResult<Client> {
        if let Some(endpoint) = &connection.endpoint {
            self.options.endpoints.check_endpoint(endpoint)?;
        }
        let http = aws_smithy_http_client::Builder::new()
            .tls_provider(tls::Provider::Rustls(tls::rustls_provider::CryptoMode::Ring))
            .build_with_resolver(endpoint::GuardedResolver {
                policy: self.options.endpoints,
            });
        let timeouts = aws_sdk_s3::config::timeout::TimeoutConfig::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .build();
        let mut config = aws_sdk_s3::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new(connection.region.clone()))
            .credentials_provider(Credentials::new(
                credentials.access_key_id.clone(),
                credentials.secret_access_key.expose().to_owned(),
                None,
                None,
                "imgstow",
            ))
            .force_path_style(connection.path_style)
            .http_client(http)
            .timeout_config(timeouts)
            .retry_config(aws_sdk_s3::config::retry::RetryConfig::standard().with_max_attempts(3))
            // Many S3-compatible services refuse the newer default checksums.
            .request_checksum_calculation(RequestChecksumCalculation::WhenRequired);
        if let Some(endpoint) = &connection.endpoint {
            config = config.endpoint_url(endpoint.clone());
        }
        Ok(Client::from_conf(config.build()))
    }

    async fn client(&self, root: &StorageRoot) -> AppResult<(Client, S3Connection)> {
        let connection = root
            .connection
            .clone()
            .ok_or_else(|| AppError::Internal("an S3 root without its connection".into()))?;
        let key = format!("{}:{}", root.id, connection.location());
        if let Some(client) = self.clients.lock().expect("clients").get(&key) {
            return Ok((client.clone(), connection));
        }
        let credentials = self.secrets.get(&connection.credential_id).await?;
        let client = self.build_client(&connection, &credentials)?;
        self.clients.lock().expect("clients").insert(key, client.clone());
        Ok((client, connection))
    }

    /// Lists one page; used to check access and availability.
    async fn probe(&self, client: &Client, connection: &S3Connection) -> AppResult<()> {
        self.count();
        client
            .list_objects_v2()
            .bucket(&connection.bucket)
            .prefix(&connection.prefix)
            .max_keys(1)
            .send()
            .await
            .map_err(|e| sdk_error(e, "the bucket cannot be listed"))?;
        Ok(())
    }

    /// Size and ETag of an object; `None` when there is none.
    async fn head(
        &self,
        client: &Client,
        connection: &S3Connection,
        path: &RelativeMediaPath,
    ) -> AppResult<Option<Head>> {
        self.count();
        match client
            .head_object()
            .bucket(&connection.bucket)
            .key(connection.key(path.as_str()))
            .send()
            .await
        {
            Ok(out) => Ok(Some(Head {
                size: u64::try_from(out.content_length().unwrap_or(0)).unwrap_or(0),
                etag: out.e_tag().unwrap_or_default().to_owned(),
                modified: out.last_modified().and_then(to_offset),
            })),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(sdk_error(e, &format!("'{}' cannot be read", path.as_str()))),
        }
    }

    /// Where a downloaded original is kept.
    fn cache_file(&self, root: &StorageRoot, path: &RelativeMediaPath) -> PathBuf {
        let digest = hex::encode(Sha256::digest(path.as_str().as_bytes()));
        let ext: String = path
            .file_name()
            .rsplit_once('.')
            .map(|(_, e)| e.chars().filter(char::is_ascii_alphanumeric).take(8).collect())
            .unwrap_or_default();
        self.options
            .cache_dir
            .join(root.id.to_string())
            .join(format!("{}.{ext}", &digest[..32]))
    }

    /// The local copy of an object, downloaded unless the cached copy still
    /// has the object's size and ETag. Returns the file and, when this call
    /// downloaded it, its SHA-256.
    async fn fetch(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<(PathBuf, Option<String>)> {
        let (client, connection) = self.client(root).await?;
        let head = self
            .head(&client, &connection, path)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("'{}' is not in the bucket", path.as_str())))?;
        let file = self.cache_file(root, path);
        let stamp = file.with_extension("etag");
        let wanted = format!("{}\n{}", head.size, head.etag);
        if let Ok(found) = tokio::fs::read_to_string(&stamp).await
            && found == wanted
            && tokio::fs::metadata(&file).await.is_ok_and(|m| m.len() == head.size)
        {
            // A hit counts as a use for the least-recently-used trimming.
            let _ = filetime_now(&file).await;
            return Ok((file, None));
        }
        let parent = file.parent().expect("cache files have a folder").to_path_buf();
        tokio::fs::create_dir_all(&parent).await.map_err(AppError::internal)?;
        let temp = parent.join(format!(".{}.part", rand::random::<u64>()));
        let result = self.download(&client, &connection, path, &head, &temp).await;
        let sha = match result {
            Ok(sha) => sha,
            Err(e) => {
                let _ = tokio::fs::remove_file(&temp).await;
                return Err(e);
            }
        };
        tokio::fs::rename(&temp, &file).await.map_err(AppError::internal)?;
        tokio::fs::write(&stamp, wanted).await.map_err(AppError::internal)?;
        self.trim_cache().await;
        Ok((file, Some(sha)))
    }

    /// Streams an object into `target`, only if it still has the ETag the
    /// size was read with, and returns the SHA-256 of the bytes.
    async fn download(
        &self,
        client: &Client,
        connection: &S3Connection,
        path: &RelativeMediaPath,
        head: &Head,
        target: &Path,
    ) -> AppResult<String> {
        self.count();
        let mut request = client
            .get_object()
            .bucket(&connection.bucket)
            .key(connection.key(path.as_str()));
        if !head.etag.is_empty() {
            request = request.if_match(&head.etag);
        }
        let out = request
            .send()
            .await
            .map_err(|e| sdk_error(e, &format!("'{}' cannot be downloaded", path.as_str())))?;
        let mut body = out.body;
        let mut file = tokio::fs::File::create(target).await.map_err(AppError::internal)?;
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        while let Some(chunk) = body.next().await {
            let chunk =
                chunk.map_err(|e| AppError::Unavailable(format!("downloading '{}' failed: {e}", path.as_str())))?;
            total += chunk.len() as u64;
            if total > head.size {
                return Err(AppError::Unavailable(format!(
                    "'{}' changed while it was downloaded",
                    path.as_str()
                )));
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await.map_err(AppError::internal)?;
        }
        file.flush().await.map_err(AppError::internal)?;
        self.usage.bytes_downloaded.fetch_add(total, Ordering::Relaxed);
        if total != head.size {
            return Err(AppError::Unavailable(format!(
                "'{}' was not downloaded completely",
                path.as_str()
            )));
        }
        Ok(hex::encode(hasher.finalize()))
    }

    /// Keeps the originals cache within its budget, removing the least
    /// recently used files first.
    async fn trim_cache(&self) {
        let _one = self.trim.lock().await;
        let root = self.options.cache_dir.clone();
        let budget = self.options.cache_budget_bytes;
        let _ = tokio::task::spawn_blocking(move || {
            let mut files = Vec::new();
            for folder in std::fs::read_dir(&root).into_iter().flatten().flatten() {
                for entry in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|e| e == "etag" || e == "part") {
                        continue;
                    }
                    if let Ok(meta) = entry.metadata() {
                        files.push((meta.modified().ok(), meta.len(), path));
                    }
                }
            }
            let mut total: u64 = files.iter().map(|f| f.1).sum();
            files.sort_by_key(|f| f.0);
            for (_, size, path) in files {
                if total <= budget {
                    break;
                }
                let _ = std::fs::remove_file(path.with_extension("etag"));
                if std::fs::remove_file(&path).is_ok() {
                    total -= size;
                }
            }
        })
        .await;
    }

    fn not_here<T>(what: &str) -> AppResult<T> {
        Err(AppError::Unsupported(format!(
            "{what} is not possible in S3 storage yet"
        )))
    }
}

struct Head {
    size: u64,
    etag: String,
    modified: Option<OffsetDateTime>,
}

async fn filetime_now(file: &Path) -> std::io::Result<()> {
    let file = file.to_path_buf();
    tokio::task::spawn_blocking(move || {
        std::fs::File::options()
            .write(true)
            .open(&file)?
            .set_modified(std::time::SystemTime::now())
    })
    .await
    .unwrap_or_else(|e| Err(std::io::Error::other(e)))
}

fn to_offset(t: &aws_smithy_types::DateTime) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(t.secs())
        .ok()?
        .replace_nanosecond(t.subsec_nanos())
        .ok()
}

fn is_not_found<E: ProvideErrorMetadata>(e: &SdkError<E>) -> bool {
    e.raw_response().is_some_and(|r| r.status().as_u16() == 404) || matches!(e.code(), Some("NoSuchKey" | "NotFound"))
}

/// Maps an SDK error to a reason without credentials: refused access is
/// `Forbidden`, a missing bucket or object `NotFound`, network trouble and
/// throttling `Unavailable` (not a property of the content).
fn sdk_error<E: ProvideErrorMetadata + std::fmt::Debug>(e: SdkError<E>, context: &str) -> AppError {
    let status = e.raw_response().map(|r| r.status().as_u16());
    let code = e.code().map(str::to_owned);
    let explained = code.as_deref().and_then(|c| match c {
        "InvalidAccessKeyId" | "SignatureDoesNotMatch" => {
            Some(format!("the access key ID or the secret access key is wrong ({c})"))
        }
        "AccessDenied" | "AllAccessDisabled" => Some(format!("this key is not allowed to do this ({c})")),
        "NoSuchBucket" => Some("the bucket does not exist".to_owned()),
        "NoSuchKey" | "NotFound" => Some("the object does not exist".to_owned()),
        "SlowDown" | "ServiceUnavailable" | "RequestTimeout" => Some(format!("the service is busy ({c})")),
        _ => None,
    });
    let detail = explained.or_else(|| code.clone()).unwrap_or_else(|| match &e {
        SdkError::DispatchFailure(_) => "the service cannot be reached".into(),
        SdkError::TimeoutError(_) => "the service did not answer in time".into(),
        SdkError::ResponseError(_) => "the answer of the service could not be read".into(),
        _ => status.map_or_else(|| "request failed".into(), |s| format!("HTTP {s}")),
    });
    let message = format!("{context}: {detail}");
    match (status, code.as_deref()) {
        (_, Some("AccessDenied" | "InvalidAccessKeyId" | "SignatureDoesNotMatch" | "AllAccessDisabled"))
        | (Some(401 | 403), _) => AppError::Forbidden(message),
        (_, Some("NoSuchBucket" | "NoSuchKey" | "NotFound")) | (Some(404), _) => AppError::NotFound(message),
        (Some(400), _) => AppError::InvalidInput(message),
        _ => AppError::Unavailable(message),
    }
}

/// Folder names that hold system or NAS bookkeeping data (as for folders).
const SKIPPED_FOLDERS: &[&str] = &["@eadir", "#recycle", "#snapshot", "@recycle", "$recycle.bin"];

/// Whether a key below the prefix is left out like a hidden file or a system
/// folder would be.
fn hidden(relative: &str) -> bool {
    relative
        .split('/')
        .any(|s| s.starts_with('.') || SKIPPED_FOLDERS.contains(&s.to_lowercase().as_str()))
}

#[async_trait]
impl StorageProvider for S3Storage {
    fn capabilities(&self, _access: AccessMode) -> StorageCapabilities {
        StorageCapabilities {
            version: 1,
            read: true,
            write: false,
            delete: false,
            range_read: true,
            list: true,
            atomic_rename: false,
            local_path_access: false,
        }
    }

    async fn resolve_folder(&self, _location: &str) -> AppResult<PathBuf> {
        Self::not_here("a folder")
    }

    async fn check_available(&self, root: &StorageRoot) -> AppResult<()> {
        let (client, connection) = self.client(root).await?;
        self.probe(&client, &connection).await
    }

    async fn scan(
        &self,
        root: &StorageRoot,
        events: tokio::sync::mpsc::Sender<ScanEvent>,
        cancel: CancellationToken,
    ) -> AppResult<()> {
        let (client, connection) = self.client(root).await?;
        let filter = &root.scan_filter;
        let mut media: Vec<(String, u64, Option<OffsetDateTime>)> = Vec::new();
        let mut sidecars: HashMap<String, (u64, Option<OffsetDateTime>)> = HashMap::new();
        let mut token: Option<String> = None;
        loop {
            if cancel.is_cancelled() {
                return Ok(());
            }
            self.count();
            let page = client
                .list_objects_v2()
                .bucket(&connection.bucket)
                .prefix(&connection.prefix)
                .max_keys(self.options.list_page_size.clamp(1, 1000))
                .set_continuation_token(token.take())
                .send()
                .await
                .map_err(|e| sdk_error(e, "the bucket cannot be listed"))?;
            for object in page.contents() {
                let Some(relative) = object.key().and_then(|k| k.strip_prefix(&connection.prefix)) else {
                    continue;
                };
                if relative.is_empty() || relative.ends_with('/') || hidden(relative) {
                    continue;
                }
                let folders_excluded = {
                    let mut folder = String::new();
                    let mut excluded = false;
                    let segments: Vec<&str> = relative.split('/').collect();
                    for segment in &segments[..segments.len() - 1] {
                        if !folder.is_empty() {
                            folder.push('/');
                        }
                        folder.push_str(segment);
                        if filter.excludes_folder(&folder) {
                            excluded = true;
                            break;
                        }
                    }
                    excluded
                };
                if folders_excluded {
                    continue;
                }
                let size = u64::try_from(object.size().unwrap_or(0)).unwrap_or(0);
                let modified = object.last_modified().and_then(to_offset);
                if relative.to_ascii_lowercase().ends_with(".xmp") {
                    sidecars.insert(relative.to_owned(), (size, modified));
                    continue;
                }
                media.push((relative.to_owned(), size, modified));
            }
            match page.next_continuation_token() {
                Some(next) if page.is_truncated() == Some(true) => token = Some(next.to_owned()),
                _ => break,
            }
        }
        let names: BTreeSet<&str> = sidecars.keys().map(String::as_str).collect();
        for (relative, size, modified) in &media {
            let name = relative.rsplit('/').next().unwrap_or(relative);
            let Some(format) = MediaFormat::from_file_name(name) else {
                continue;
            };
            if !filter.accepts_file(relative) {
                continue;
            }
            let event = match RelativeMediaPath::new(relative.clone()) {
                Ok(path) => ScanEvent::File(DiscoveredFile {
                    sidecar: sidecar_of(relative, &names, &sidecars),
                    path,
                    format,
                    size_bytes: *size,
                    modified_at: *modified,
                }),
                Err(reason) => ScanEvent::Skipped {
                    item: relative.clone(),
                    message: format!("not cataloged: {reason}"),
                },
            };
            if events.send(event).await.is_err() || cancel.is_cancelled() {
                return Ok(());
            }
        }
        Ok(())
    }

    async fn sha256(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<String> {
        let (file, fresh) = self.fetch(root, path).await?;
        if let Some(sha) = fresh {
            return Ok(sha);
        }
        tokio::task::spawn_blocking(move || {
            use std::io::Read;
            let mut f = std::fs::File::open(&file)?;
            let mut hasher = Sha256::new();
            let mut buffer = vec![0u8; 1 << 16];
            loop {
                let n = f.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buffer[..n]);
            }
            Ok::<_, std::io::Error>(hex::encode(hasher.finalize()))
        })
        .await
        .map_err(AppError::internal)?
        .map_err(AppError::internal)
    }

    async fn local_file(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<PathBuf> {
        Ok(self.fetch(root, path).await?.0)
    }

    async fn read_export_file(&self, _folder: &Path, _name: &str, _max_bytes: u64) -> AppResult<(Vec<u8>, String)> {
        Self::not_here("reading an export")
    }

    async fn read_sidecar(&self, root: &StorageRoot, path: &RelativeMediaPath, max_bytes: u64) -> AppResult<Vec<u8>> {
        let (client, connection) = self.client(root).await?;
        self.count();
        let out = client
            .get_object()
            .bucket(&connection.bucket)
            .key(connection.key(path.as_str()))
            .range(format!("bytes=0-{max_bytes}"))
            .send()
            .await
            .map_err(|e| sdk_error(e, &format!("'{}' cannot be read", path.as_str())))?;
        let bytes = out
            .body
            .collect()
            .await
            .map_err(|e| AppError::Unavailable(format!("reading '{}' failed: {e}", path.as_str())))?
            .into_bytes();
        self.usage
            .bytes_downloaded
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        if bytes.len() as u64 > max_bytes {
            return Err(AppError::InvalidInput(format!(
                "'{}' is larger than {max_bytes} bytes",
                path.as_str()
            )));
        }
        Ok(bytes.to_vec())
    }

    async fn managed_folder_candidate(&self, _location: &str) -> AppResult<PathBuf> {
        Self::not_here("a managed folder")
    }

    async fn prepare_managed_folder(&self, _folder: &Path, _root: StorageRootId) -> AppResult<()> {
        Self::not_here("a managed folder")
    }

    async fn root_marker(&self, _root: &StorageRoot) -> AppResult<RootMarker> {
        Self::not_here("a managed folder")
    }

    async fn delete_managed_file(
        &self,
        _root: &StorageRoot,
        _path: &RelativeMediaPath,
        _size_bytes: u64,
        _modified_at: Option<OffsetDateTime>,
    ) -> AppResult<FileDeletion> {
        Self::not_here("deleting")
    }

    async fn write_root_marker(&self, _root: &StorageRoot) -> AppResult<()> {
        Self::not_here("a managed folder")
    }

    async fn stat_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
    ) -> AppResult<Option<(u64, Option<OffsetDateTime>)>> {
        let (client, connection) = self.client(root).await?;
        Ok(self
            .head(&client, &connection, path)
            .await?
            .map(|h| (h.size, h.modified)))
    }

    async fn connect_s3(&self, connection: &S3Connection, credentials: &S3Credentials) -> AppResult<()> {
        let client = self.build_client(connection, credentials)?;
        self.probe(&client, connection).await?;
        self.secrets.put(&connection.credential_id, credentials).await
    }

    async fn forget_credentials(&self, credential_id: &str) -> AppResult<()> {
        self.clients
            .lock()
            .expect("clients")
            .retain(|key, _| !key.starts_with(&format!("{credential_id}:")));
        self.secrets.delete(credential_id).await
    }

    async fn free_space(&self, _dir: &Path) -> AppResult<Option<u64>> {
        Ok(None)
    }

    async fn probe_writable(&self, _dir: &Path) -> AppResult<()> {
        Self::not_here("writing")
    }

    async fn exists(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<bool> {
        Ok(self.stat_file(root, path).await?.is_some())
    }

    async fn stat(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<(u64, Option<OffsetDateTime>)> {
        self.stat_file(root, path)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("'{}' is not in the bucket", path.as_str())))
    }

    async fn stage_copy(
        &self,
        _source: &StorageRoot,
        _path: &RelativeMediaPath,
        _target: &StorageRoot,
        _staging: &str,
    ) -> AppResult<String> {
        Self::not_here("importing")
    }

    async fn staged_sha256(&self, _target: &StorageRoot, _staging: &str) -> AppResult<Option<String>> {
        Self::not_here("importing")
    }

    async fn publish_staged(&self, _target: &StorageRoot, _staging: &str, _path: &RelativeMediaPath) -> AppResult<()> {
        Self::not_here("importing")
    }

    async fn discard_staged(&self, _target: &StorageRoot, _staging: &str) -> AppResult<()> {
        Ok(())
    }

    async fn create_export_dir(&self, _parent: &Path, _name: &str) -> AppResult<PathBuf> {
        Self::not_here("an export folder")
    }

    async fn write_export_files(&self, _dir: &Path, _files: Vec<ExportWrite>) -> AppResult<Vec<Option<String>>> {
        Self::not_here("an export folder")
    }

    async fn copy_into_export(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        dir: &Path,
        rel: &str,
    ) -> AppResult<Result<ExportFileSum, String>> {
        let target = RelativeMediaPath::new(rel)
            .map_err(|e| AppError::InvalidInput(format!("invalid export path '{rel}': {e}")))?;
        let (client, connection) = self.client(root).await?;
        let head = match self.head(&client, &connection, path).await {
            Ok(Some(head)) => head,
            Ok(None) => return Ok(Err(format!("'{}' is not in the bucket", path.as_str()))),
            Err(e) => return Ok(Err(format!("the original cannot be read ({e})"))),
        };
        let mut to = dir.to_path_buf();
        for segment in target.as_str().split('/') {
            to.push(segment);
        }
        if let Some(parent) = to.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(AppError::internal)?;
        }
        if tokio::fs::symlink_metadata(&to).await.is_ok() {
            return Ok(Err(format!("'{rel}' was already written")));
        }
        match self.download(&client, &connection, path, &head, &to).await {
            Ok(sha256) => {
                if let Some(modified) = head.modified {
                    let file = to.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        std::fs::File::options()
                            .write(true)
                            .open(&file)
                            .and_then(|f| f.set_modified(modified.into()))
                    })
                    .await;
                }
                Ok(Ok(ExportFileSum {
                    path: rel.to_owned(),
                    size: head.size,
                    sha256,
                }))
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&to).await;
                Ok(Err(format!("the original cannot be read ({e})")))
            }
        }
    }

    async fn flush_export_file(&self, _dir: &Path, _rel: &str) -> AppResult<()> {
        Self::not_here("an export folder")
    }

    async fn export_checksums(&self, _dir: &Path) -> AppResult<Vec<ExportFileSum>> {
        Self::not_here("an export folder")
    }

    async fn finish_export_dir(&self, _dir: &Path, _name: &str) -> AppResult<String> {
        Self::not_here("an export folder")
    }

    async fn remove_partial_export(&self, _dir: &Path) -> AppResult<()> {
        Self::not_here("an export folder")
    }
}

/// The XMP sidecar of a medium, chosen like for folders: `<name>.xmp` before
/// `<stem>.xmp`, lower or upper case extension, in the same folder.
fn sidecar_of(
    relative: &str,
    names: &BTreeSet<&str>,
    sidecars: &HashMap<String, (u64, Option<OffsetDateTime>)>,
) -> Option<SidecarFile> {
    let (folder, name) = relative.rsplit_once('/').map_or(("", relative), |(f, n)| (f, n));
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    for base in [name, stem] {
        for ext in ["xmp", "XMP"] {
            let candidate = if folder.is_empty() {
                format!("{base}.{ext}")
            } else {
                format!("{folder}/{base}.{ext}")
            };
            if names.contains(candidate.as_str()) {
                let (size, modified) = sidecars[&candidate];
                return Some(SidecarFile {
                    path: RelativeMediaPath::new(candidate).ok()?,
                    size_bytes: size,
                    modified_at: modified,
                });
            }
        }
    }
    None
}
