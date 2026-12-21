//! S3 and S3-compatible object storage for imgstow (STO-02, ADR 0047, 0048).
//!
//! A bucket or a prefix of it is cataloged: listed page by page,
//! read with streaming downloads and range requests. An object's key is not a
//! local path: the relative path of a medium is the key without the root's
//! prefix. External tools (libvips, FFmpeg) need a local file, so originals
//! are downloaded into a bounded cache, checked against the object's size and
//! ETag before reuse. The ETag is never taken for a content hash; SHA-256 is
//! computed from the bytes.
//!
//! A managed root (ADR 0048) is written to as well. Imports stage the file
//! locally and verify it; publishing uploads it with SHA-256 checksums (per
//! part for large files) and `If-None-Match: *`, so nothing is replaced and a
//! half-finished upload is never visible. The object carries imgstow's
//! SHA-256, so a retry after a crash recognises its own upload.
//!
//! Every connection goes through [`EndpointPolicy`]; credentials come from
//! [`SecretFiles`] and are never logged.

pub mod endpoint;
pub mod quota;
pub mod secrets;
#[cfg(feature = "test-server")]
pub mod testing;

pub use endpoint::EndpointPolicy;
pub use secrets::SecretFiles;

use async_trait::async_trait;
use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region, RequestChecksumCalculation};
use aws_sdk_s3::error::{ProvideErrorMetadata, SdkError};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{ChecksumAlgorithm, CompletedMultipartUpload, CompletedPart};
use aws_smithy_http_client::tls;
use imgstow_application::model::{FileDeletion, SidecarFile, StorageRoot};
use imgstow_application::ports::{
    DiscoveredFile, ExportFileSum, ExportWrite, RootMarker, ScanEvent, StorageCapabilities, StorageProvider,
    StorageUsage,
};
use imgstow_application::s3::{S3Connection, S3Credentials};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AccessMode, Availability, MediaFormat, RelativeMediaPath, StorageRootId};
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
    /// Staged imports waiting to be uploaded (next to the cache by default).
    pub staging_dir: PathBuf,
    /// Files up to this size are uploaded in one request, larger ones in
    /// parts of this size (S3 needs at least 5 MiB per part but the last).
    pub part_size: u64,
    /// The originals cache is trimmed to this size, least recently used
    /// first; a single larger original is still downloaded.
    pub cache_budget_bytes: u64,
    pub endpoints: EndpointPolicy,
    /// Endpoints the operator chose (provided storage, ADR 0065): reached
    /// even where [`S3Options::endpoints`] would refuse them, for example a
    /// storage service in the operator's private network.
    pub trusted_endpoints: Vec<String>,
    /// The quota of the tenant's provided storage (ADR 0066).
    pub quota: Option<std::sync::Arc<quota::Quota>>,
    /// Objects per listing request (1–1000; S3's maximum is 1000).
    pub list_page_size: i32,
}

impl S3Options {
    pub fn new(secrets_dir: PathBuf, cache_dir: PathBuf) -> Self {
        let staging_dir = cache_dir.with_file_name("s3-staging");
        Self {
            secrets_dir,
            cache_dir,
            staging_dir,
            part_size: 16 << 20,
            cache_budget_bytes: 2 << 30,
            endpoints: EndpointPolicy::default(),
            trusted_endpoints: Vec::new(),
            quota: None,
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
    pub bytes_uploaded: AtomicU64,
    /// The same per root location (bucket and prefix).
    per_root: Mutex<HashMap<String, StorageUsage>>,
}

/// Work area below a managed root's prefix: hidden from scans.
const WORK_DIR: &str = ".imgstow/";
/// Object metadata with imgstow's SHA-256 of the content (hex).
const META_SHA256: &str = "imgstow-sha256";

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

    /// Counts a request; refuses it when it would exceed the day's requests
    /// of the provided storage (ADR 0066).
    fn count(&self, connection: &S3Connection) -> AppResult<()> {
        if let Some(quota) = self.covering(connection) {
            quota.request()?;
        }
        self.usage.requests.fetch_add(1, Ordering::Relaxed);
        self.per_root(connection, |u| u.requests += 1);
        Ok(())
    }

    /// The quota that covers a root, if it lies in the provided storage.
    fn covering(&self, connection: &S3Connection) -> Option<&quota::Quota> {
        self.options.quota.as_deref().filter(|q| q.covers(connection))
    }

    /// Usage and limits of the provided storage, when it has a quota.
    pub fn quota_usage(&self) -> Option<quota::QuotaUsage> {
        self.options.quota.as_deref().map(quota::Quota::usage)
    }

    /// Measures the bytes below the tenant's prefix of the provided storage
    /// (ADR 0066). `connection` and `credentials` are those of the provided
    /// storage; the listing is the operator's and counts toward no quota.
    pub async fn measure_quota(&self, connection: &S3Connection, credentials: &S3Credentials) -> AppResult<u64> {
        let Some(quota) = self.options.quota.as_deref() else {
            return Ok(0);
        };
        let (bucket, prefix) = quota.scope();
        let client = self.build_client(connection, credentials)?;
        let mut total = 0u64;
        let mut token: Option<String> = None;
        loop {
            let page = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .set_continuation_token(token.take())
                .send()
                .await
                .map_err(|e| sdk_error(e, "the provided storage cannot be measured"))?;
            total += page
                .contents()
                .iter()
                .map(|o| u64::try_from(o.size().unwrap_or(0)).unwrap_or(0))
                .sum::<u64>();
            match page.next_continuation_token() {
                Some(next) if page.is_truncated().unwrap_or(false) => token = Some(next.to_owned()),
                _ => break,
            }
        }
        quota.measured(total);
        Ok(total)
    }

    fn downloaded(&self, connection: &S3Connection, bytes: u64) {
        self.usage.bytes_downloaded.fetch_add(bytes, Ordering::Relaxed);
        self.per_root(connection, |u| u.bytes_downloaded += bytes);
    }

    fn uploaded(&self, connection: &S3Connection, bytes: u64) {
        self.usage.bytes_uploaded.fetch_add(bytes, Ordering::Relaxed);
        self.per_root(connection, |u| u.bytes_uploaded += bytes);
    }

    fn per_root(&self, connection: &S3Connection, change: impl FnOnce(&mut StorageUsage)) {
        if let Ok(mut map) = self.usage.per_root.lock() {
            change(map.entry(connection.location()).or_default());
        }
    }

    fn build_client(&self, connection: &S3Connection, credentials: &S3Credentials) -> AppResult<Client> {
        let trusted = connection
            .endpoint
            .as_ref()
            .is_some_and(|e| self.options.trusted_endpoints.contains(e));
        let policy = if trusted {
            EndpointPolicy {
                allow_private: true,
                allow_http: true,
            }
        } else {
            self.options.endpoints
        };
        if let Some(endpoint) = &connection.endpoint {
            policy.check_endpoint(endpoint)?;
        }
        let http = aws_smithy_http_client::Builder::new()
            .tls_provider(tls::Provider::Rustls(tls::rustls_provider::CryptoMode::Ring))
            .build_with_resolver(endpoint::GuardedResolver { policy });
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
        self.count(connection)?;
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
        self.count(connection)?;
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
                sha256: out.metadata().and_then(|m| m.get(META_SHA256)).cloned(),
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
        self.count(connection)?;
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
        self.downloaded(connection, total);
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

    /// Refuses writing below a root imgstow only references.
    fn writable(root: &StorageRoot) -> AppResult<()> {
        if root.access_mode == AccessMode::ReadWrite {
            Ok(())
        } else {
            Err(AppError::Forbidden(format!(
                "'{}' is referenced storage; imgstow never changes its objects",
                root.display_name
            )))
        }
    }

    /// Local file of a staged import. The name is imgstow's (a UUID); it is
    /// still checked to be a plain name.
    fn staging_file(&self, target: &StorageRoot, staging: &str) -> AppResult<PathBuf> {
        let valid = !staging.is_empty()
            && staging.len() <= 64
            && staging.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !valid {
            return Err(AppError::InvalidInput("invalid staging name".into()));
        }
        Ok(self
            .options
            .staging_dir
            .join(target.id.to_string())
            .join(format!("{staging}.part")))
    }

    /// Uploads a local file to `key` unless the key exists. Returns the new
    /// object's ETag; `Ok(None)` when the key is taken.
    async fn upload_new(
        &self,
        client: &Client,
        connection: &S3Connection,
        key: &str,
        file: &Path,
        size: u64,
        sha256: &str,
    ) -> AppResult<Option<String>> {
        let context = format!("'{key}' cannot be uploaded");
        if let Some(quota) = self.covering(connection) {
            quota.reserve(size)?;
        }
        if size <= self.options.part_size {
            let bytes = tokio::fs::read(file).await.map_err(AppError::internal)?;
            self.count(connection)?;
            let sent = client
                .put_object()
                .bucket(&connection.bucket)
                .key(key)
                .checksum_sha256(base64_sha256(&bytes))
                .content_length(i64::try_from(size).unwrap_or(i64::MAX))
                .metadata(META_SHA256, sha256)
                .if_none_match("*")
                .body(ByteStream::from(bytes))
                .send()
                .await;
            return match sent {
                Ok(out) => {
                    self.uploaded(connection, size);
                    if let Some(quota) = self.covering(connection) {
                        quota.stored(size);
                    }
                    Ok(Some(out.e_tag().unwrap_or_default().to_owned()))
                }
                Err(e) if is_precondition(&e) => Ok(None),
                Err(e) => Err(sdk_error(e, &context)),
            };
        }
        // In parts; an upload is invisible until it is completed.
        self.count(connection)?;
        let created = client
            .create_multipart_upload()
            .bucket(&connection.bucket)
            .key(key)
            .checksum_algorithm(ChecksumAlgorithm::Sha256)
            .metadata(META_SHA256, sha256)
            .send()
            .await
            .map_err(|e| sdk_error(e, &context))?;
        let upload_id = created
            .upload_id()
            .ok_or_else(|| AppError::Unavailable(format!("{context}: the service started no upload")))?
            .to_owned();
        let result = self.upload_parts(client, connection, key, &upload_id, file, size).await;
        if matches!(result, Ok(Some(_))) {
            if let Some(quota) = self.covering(connection) {
                quota.stored(size);
            }
        } else {
            // Cleaning up is never refused by a quota.
            let _ = self.count(connection);
            let _ = client
                .abort_multipart_upload()
                .bucket(&connection.bucket)
                .key(key)
                .upload_id(&upload_id)
                .send()
                .await;
        }
        result
    }

    async fn upload_parts(
        &self,
        client: &Client,
        connection: &S3Connection,
        key: &str,
        upload_id: &str,
        file: &Path,
        size: u64,
    ) -> AppResult<Option<String>> {
        use tokio::io::AsyncReadExt;
        let context = format!("'{key}' cannot be uploaded");
        let mut input = tokio::fs::File::open(file).await.map_err(AppError::internal)?;
        let mut parts = Vec::new();
        let mut sent = 0u64;
        let mut number = 1;
        while sent < size {
            let length = (size - sent).min(self.options.part_size);
            let mut bytes = vec![0u8; usize::try_from(length).map_err(AppError::internal)?];
            input.read_exact(&mut bytes).await.map_err(AppError::internal)?;
            let checksum = base64_sha256(&bytes);
            self.count(connection)?;
            let out = client
                .upload_part()
                .bucket(&connection.bucket)
                .key(key)
                .upload_id(upload_id)
                .part_number(number)
                .checksum_sha256(&checksum)
                .content_length(i64::try_from(length).unwrap_or(i64::MAX))
                .body(ByteStream::from(bytes))
                .send()
                .await
                .map_err(|e| sdk_error(e, &context))?;
            self.uploaded(connection, length);
            parts.push(
                CompletedPart::builder()
                    .part_number(number)
                    .set_e_tag(out.e_tag().map(str::to_owned))
                    .checksum_sha256(out.checksum_sha256().unwrap_or(&checksum))
                    .build(),
            );
            sent += length;
            number += 1;
        }
        self.count(connection)?;
        let completed = client
            .complete_multipart_upload()
            .bucket(&connection.bucket)
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(CompletedMultipartUpload::builder().set_parts(Some(parts)).build())
            .if_none_match("*")
            .send()
            .await;
        match completed {
            Ok(out) => Ok(Some(out.e_tag().unwrap_or_default().to_owned())),
            Err(e) if is_precondition(&e) => Ok(None),
            Err(e) => Err(sdk_error(e, &context)),
        }
    }

    /// Keeps a just uploaded file as the cached original, so reading it back
    /// for metadata and thumbnails downloads nothing.
    async fn keep_as_cached(&self, root: &StorageRoot, path: &RelativeMediaPath, staged: &Path, size: u64, etag: &str) {
        let file = self.cache_file(root, path);
        let stamp = file.with_extension("etag");
        let kept = async {
            if etag.is_empty() {
                return Err(std::io::Error::other("no ETag"));
            }
            tokio::fs::create_dir_all(file.parent().expect("cache files have a folder")).await?;
            let _ = tokio::fs::remove_file(&stamp).await;
            tokio::fs::rename(staged, &file).await?;
            tokio::fs::write(&stamp, format!("{size}\n{etag}")).await
        }
        .await;
        if kept.is_err() {
            let _ = tokio::fs::remove_file(staged).await;
        }
        self.trim_cache().await;
    }

    /// Forgets the cached copy of an object.
    async fn drop_cached(&self, root: &StorageRoot, path: &RelativeMediaPath) {
        let file = self.cache_file(root, path);
        let _ = tokio::fs::remove_file(file.with_extension("etag")).await;
        let _ = tokio::fs::remove_file(&file).await;
    }

    /// Small object with a fixed body below the work area.
    async fn put_work_object(
        &self,
        client: &Client,
        connection: &S3Connection,
        name: &str,
        body: Vec<u8>,
    ) -> AppResult<()> {
        self.count(connection)?;
        client
            .put_object()
            .bucket(&connection.bucket)
            .key(format!("{}{WORK_DIR}{name}", connection.prefix))
            .checksum_sha256(base64_sha256(&body))
            .body(ByteStream::from(body))
            .send()
            .await
            .map_err(|e| sdk_error(e, "the bucket cannot be written to"))?;
        Ok(())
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
    /// imgstow's SHA-256, on objects imgstow uploaded.
    sha256: Option<String>,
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

/// Whole seconds: listings report milliseconds, HEAD only seconds, and both
/// must describe the same object alike.
fn to_offset(t: &aws_smithy_types::DateTime) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(t.secs()).ok()
}

/// Whether a conditional request failed because of the object's state.
fn is_precondition<E: ProvideErrorMetadata>(e: &SdkError<E>) -> bool {
    e.raw_response()
        .is_some_and(|r| matches!(r.status().as_u16(), 409 | 412))
        || matches!(e.code(), Some("PreconditionFailed" | "ConditionalRequestConflict"))
}

/// SHA-256 of a local file (hex) and its size; blocking.
fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = std::io::Read::read(&mut file, &mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        total += n as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}

/// Copies `from` to the new file `to` (never replacing one), flushed to
/// disk; returns the SHA-256 of the bytes read; blocking.
fn copy_new(from: &Path, to: &Path) -> std::io::Result<String> {
    let mut input = std::fs::File::open(from)?;
    let mut output = std::fs::File::create_new(to)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = std::io::Read::read(&mut input, &mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        std::io::Write::write_all(&mut output, &buffer[..n])?;
    }
    output.sync_all()?;
    Ok(hex::encode(hasher.finalize()))
}

fn base64_sha256(bytes: &[u8]) -> String {
    aws_smithy_types::base64::encode(Sha256::digest(bytes))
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
    fn capabilities(&self, access: AccessMode) -> StorageCapabilities {
        let managed = access == AccessMode::ReadWrite;
        StorageCapabilities {
            version: 1,
            read: true,
            write: managed,
            delete: managed,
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
            self.count(&connection)?;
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
        self.count(&connection)?;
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
        self.downloaded(&connection, bytes.len() as u64);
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

    async fn root_marker(&self, root: &StorageRoot) -> AppResult<RootMarker> {
        let (client, connection) = self.client(root).await?;
        self.count(&connection)?;
        let got = client
            .get_object()
            .bucket(&connection.bucket)
            .key(format!("{}{WORK_DIR}root", connection.prefix))
            .range("bytes=0-255")
            .send()
            .await;
        let out = match got {
            Ok(out) => out,
            Err(e) if is_not_found(&e) => return Ok(RootMarker::Missing),
            Err(e) => return Err(sdk_error(e, "the marker of the managed storage cannot be read")),
        };
        let bytes = out
            .body
            .collect()
            .await
            .map_err(|e| AppError::Unavailable(format!("reading the marker failed: {e}")))?
            .into_bytes();
        let found = String::from_utf8_lossy(&bytes).trim().to_owned();
        Ok(if found == root.id.to_string() {
            RootMarker::Matches
        } else {
            RootMarker::Other(found.chars().take(64).collect())
        })
    }

    async fn delete_managed_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
    ) -> AppResult<FileDeletion> {
        Self::writable(root)?;
        let (client, connection) = self.client(root).await?;
        let Some(head) = self.head(&client, &connection, path).await? else {
            return Ok(FileDeletion::Gone);
        };
        if head.size != size_bytes || head.modified != modified_at {
            return Ok(FileDeletion::Changed);
        }
        self.count(&connection)?;
        let mut request = client
            .delete_object()
            .bucket(&connection.bucket)
            .key(connection.key(path.as_str()));
        if !head.etag.is_empty() {
            // Only the object that was checked (services without conditional
            // deletes ignore the header; the check above still applies).
            request = request.if_match(&head.etag);
        }
        match request.send().await {
            Ok(_) => {}
            Err(e) if is_precondition(&e) => return Ok(FileDeletion::Changed),
            Err(e) => return Err(sdk_error(e, &format!("'{}' cannot be deleted", path.as_str()))),
        }
        self.drop_cached(root, path).await;
        Ok(FileDeletion::Deleted)
    }

    async fn write_root_marker(&self, root: &StorageRoot) -> AppResult<()> {
        Self::writable(root)?;
        let (client, connection) = self.client(root).await?;
        self.put_work_object(&client, &connection, "root", root.id.to_string().into_bytes())
            .await
    }

    async fn write_sidecar(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        bytes: Vec<u8>,
    ) -> AppResult<SidecarFile> {
        Self::writable(root)?;
        let (client, connection) = self.client(root).await?;
        let size = bytes.len() as u64;
        if let Some(quota) = self.covering(&connection) {
            quota.reserve(size)?;
        }
        self.count(&connection)?;
        // One request replaces the object as a whole: never half written.
        client
            .put_object()
            .bucket(&connection.bucket)
            .key(connection.key(path.as_str()))
            .checksum_sha256(base64_sha256(&bytes))
            .body(ByteStream::from(bytes))
            .send()
            .await
            .map_err(|e| sdk_error(e, &format!("'{}' cannot be written", path.as_str())))?;
        self.uploaded(&connection, size);
        if let Some(quota) = self.covering(&connection) {
            quota.stored(size);
        }
        let head = self.head(&client, &connection, path).await?;
        Ok(SidecarFile {
            path: path.clone(),
            size_bytes: size,
            modified_at: head.and_then(|h| h.modified),
        })
    }

    async fn writable_space(&self, root: &StorageRoot) -> AppResult<Option<u64>> {
        Self::writable(root)?;
        let (client, connection) = self.client(root).await?;
        let name = format!("probe-{:016x}", rand::random::<u64>());
        self.put_work_object(&client, &connection, &name, Vec::new()).await?;
        self.count(&connection)?;
        client
            .delete_object()
            .bucket(&connection.bucket)
            .key(format!("{}{WORK_DIR}{name}", connection.prefix))
            .send()
            .await
            .map_err(|e| sdk_error(e, "the bucket does not allow deleting imgstow's own objects"))?;
        // Object storage has no free space to check.
        Ok(None)
    }

    fn provided_quota(&self) -> Option<imgstow_application::s3::ProvidedQuota> {
        self.quota_usage().map(|u| imgstow_application::s3::ProvidedQuota {
            storage_bytes_limit: u.limits.storage_bytes,
            stored_bytes: u.stored_bytes,
            requests_per_day_limit: u.limits.requests_per_day,
            requests_today: u.requests_today,
        })
    }

    fn usage(&self, root: &StorageRoot) -> Option<StorageUsage> {
        let location = root.connection.as_ref()?.location();
        let map = self.usage.per_root.lock().ok()?;
        Some(map.get(&location).cloned().unwrap_or_default())
    }

    async fn prepare_managed_root(&self, root: &StorageRoot) -> AppResult<()> {
        Self::writable(root)?;
        let (client, connection) = self.client(root).await?;
        self.count(&connection)?;
        let listed = client
            .list_objects_v2()
            .bucket(&connection.bucket)
            .prefix(&connection.prefix)
            .max_keys(100)
            .send()
            .await
            .map_err(|e| sdk_error(e, "the bucket cannot be listed"))?;
        let work = format!("{}{WORK_DIR}", connection.prefix);
        let foreign = listed
            .contents()
            .iter()
            .filter_map(|o| o.key())
            .any(|key| !key.starts_with(&work));
        if foreign || listed.is_truncated() == Some(true) {
            return Err(AppError::Conflict(format!(
                "'{}' is not empty; managed storage starts in an empty bucket or folder",
                connection.location()
            )));
        }
        if let RootMarker::Other(other) = self.root_marker(root).await? {
            return Err(AppError::Conflict(format!(
                "'{}' is already managed storage of another library ({other})",
                connection.location()
            )));
        }
        self.writable_space(root).await?;
        self.write_root_marker(root).await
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
        self.secrets.put(&connection.credential_id, credentials).await?;
        // Clients made with earlier credentials of this root are dropped.
        let prefix = format!("{}:", connection.credential_id);
        self.clients
            .lock()
            .expect("clients")
            .retain(|key, _| !key.starts_with(&prefix));
        Ok(())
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
        source: &StorageRoot,
        path: &RelativeMediaPath,
        target: &StorageRoot,
        staging: &str,
    ) -> AppResult<String> {
        let file = self.local_file(source, path).await?;
        self.stage_file(&file, target, staging).await
    }

    async fn stage_file(&self, file: &Path, target: &StorageRoot, staging: &str) -> AppResult<String> {
        Self::writable(target)?;
        if target.availability == Availability::Offline {
            self.check_available(target).await?;
        }
        let to = self.staging_file(target, staging)?;
        let from = file.to_path_buf();
        tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(to.parent().expect("staging files have a folder"))?;
            copy_new(&from, &to).inspect_err(|_| {
                let _ = std::fs::remove_file(&to);
            })
        })
        .await
        .map_err(AppError::internal)?
        .map_err(|e| AppError::Internal(format!("cannot stage the copy: {e}")))
    }

    async fn staged_sha256(&self, target: &StorageRoot, staging: &str) -> AppResult<Option<String>> {
        let file = self.staging_file(target, staging)?;
        match tokio::task::spawn_blocking(move || hash_file(&file))
            .await
            .map_err(AppError::internal)?
        {
            Ok((sha, _)) => Ok(Some(sha)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(AppError::Internal(format!("cannot read the staged copy: {e}"))),
        }
    }

    async fn publish_staged(&self, target: &StorageRoot, staging: &str, path: &RelativeMediaPath) -> AppResult<()> {
        Self::writable(target)?;
        let (client, connection) = self.client(target).await?;
        let file = self.staging_file(target, staging)?;
        let (sha, size) = {
            let file = file.clone();
            tokio::task::spawn_blocking(move || hash_file(&file))
                .await
                .map_err(AppError::internal)?
                .map_err(|e| AppError::Internal(format!("cannot read the staged copy: {e}")))?
        };
        let key = connection.key(path.as_str());
        match self.upload_new(&client, &connection, &key, &file, size, &sha).await? {
            Some(etag) => {
                self.keep_as_cached(target, path, &file, size, &etag).await;
                Ok(())
            }
            None => {
                // Taken: by this very file when a crash came after the upload
                // and before the journal noted it, otherwise by another one.
                match self.head(&client, &connection, path).await? {
                    Some(head) if head.size == size && head.sha256.as_deref() == Some(sha.as_str()) => {
                        let _ = tokio::fs::remove_file(&file).await;
                        Ok(())
                    }
                    _ => Err(AppError::Conflict(format!("'{}' already exists", path.as_str()))),
                }
            }
        }
    }

    async fn discard_staged(&self, target: &StorageRoot, staging: &str) -> AppResult<()> {
        let file = self.staging_file(target, staging)?;
        match tokio::fs::remove_file(&file).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(AppError::Internal(format!("cannot remove the staged copy: {e}"))),
        }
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
