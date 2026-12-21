//! S3 and S3-compatible storage roots (STO-02, ADR 0047): the connection kept
//! in the catalog (never a secret), the request for a new root and its
//! validation. Credentials go to the storage provider's secret store and are
//! never returned, logged or written to the catalog.

use crate::model::StorageRoot;
use crate::ports::StorageProvider;
use crate::service::App;
use crate::{AppError, AppResult};
use imgstow_domain::{AccessMode, Availability, LibraryId, StorageRootId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use utoipa::ToSchema;

/// Where an S3 root lives. Stored with the root; holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct S3Connection {
    /// Endpoint of an S3-compatible service (`https://host[:port]`); `None`
    /// for AWS, where the region selects the endpoint.
    pub endpoint: Option<String>,
    pub region: String,
    pub bucket: String,
    /// Key prefix of the root: empty (the whole bucket) or ending in `/`.
    pub prefix: String,
    /// Path-style addressing (`endpoint/bucket/key`) instead of
    /// virtual-hosted style (`bucket.endpoint/key`).
    pub path_style: bool,
    /// Name of the credentials in the provider's secret store.
    pub credential_id: String,
}

impl S3Connection {
    /// The canonical location of the root: `s3://bucket/prefix` on AWS,
    /// `endpoint/bucket/prefix` elsewhere.
    pub fn location(&self) -> String {
        match &self.endpoint {
            None => format!("s3://{}/{}", self.bucket, self.prefix),
            Some(endpoint) => format!("{endpoint}/{}/{}", self.bucket, self.prefix),
        }
    }

    /// The full key of `relative` below the prefix.
    pub fn key(&self, relative: &str) -> String {
        format!("{}{relative}", self.prefix)
    }

    /// Whether two roots would list the same objects: same service and
    /// bucket, and one prefix inside the other.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint
            && self.bucket == other.bucket
            && (self.prefix.starts_with(&other.prefix) || other.prefix.starts_with(&self.prefix))
    }
}

/// A secret value: never printed, serialized or compared in variable time.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Access key of an S3 root.
#[derive(Debug, Clone)]
pub struct S3Credentials {
    pub access_key_id: String,
    pub secret_access_key: Secret,
}

/// A new S3 root (read-only cataloging of a bucket or a prefix).
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct S3RootRequest {
    /// Shown name; defaults to `bucket/prefix`.
    #[serde(default)]
    pub display_name: Option<String>,
    /// `https://host[:port]` of an S3-compatible service; empty for AWS.
    #[serde(default)]
    pub endpoint: Option<String>,
    /// Region; empty: `us-east-1`.
    #[serde(default)]
    pub region: String,
    pub bucket: String,
    #[serde(default)]
    pub prefix: String,
    /// Path-style addressing; defaults to on for other services, off for AWS.
    #[serde(default)]
    pub path_style: Option<bool>,
    pub access_key_id: String,
    #[schema(value_type = String, format = Password)]
    pub secret_access_key: Secret,
    /// Managed storage that imports copy into (ADR 0048): the bucket or
    /// prefix must be empty and the key allowed to write and delete. Default:
    /// referenced, only read.
    #[serde(default)]
    pub managed: bool,
}

impl S3RootRequest {
    /// Checks and normalizes the request into a connection (with
    /// `credential_id`), the credentials and the shown name.
    pub fn validate(self, credential_id: &str) -> AppResult<(S3Connection, S3Credentials, String)> {
        let endpoint = match self.endpoint.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(e) => Some(validate_endpoint(e)?),
        };
        let region = match self.region.trim() {
            "" => "us-east-1".to_owned(),
            r if r.len() <= 32
                && r.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') =>
            {
                r.to_owned()
            }
            _ => return Err(invalid("the region may only contain lowercase letters, digits and '-'")),
        };
        let bucket = validate_bucket(self.bucket.trim())?;
        let prefix = validate_prefix(&self.prefix)?;
        let credentials = S3CredentialsRequest {
            access_key_id: self.access_key_id,
            secret_access_key: self.secret_access_key,
        }
        .validate()?;
        let path_style = self.path_style.unwrap_or(endpoint.is_some());
        let connection = S3Connection {
            endpoint,
            region,
            bucket,
            prefix,
            path_style,
            credential_id: credential_id.to_owned(),
        };
        let display = match self.display_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name.chars().take(200).collect(),
            _ => format!("{}/{}", connection.bucket, connection.prefix)
                .trim_end_matches('/')
                .to_owned(),
        };
        Ok((connection, credentials, display))
    }
}

/// New credentials for an S3 root, for example after a restore, which does
/// not bring them back (ADR 0061).
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct S3CredentialsRequest {
    pub access_key_id: String,
    #[schema(value_type = String, format = Password)]
    pub secret_access_key: Secret,
}

impl S3CredentialsRequest {
    pub fn validate(self) -> AppResult<S3Credentials> {
        let key_id = self.access_key_id.trim();
        if key_id.is_empty() || key_id.len() > 128 || !key_id.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(invalid("the access key id is missing or not valid"));
        }
        let secret = self.secret_access_key.expose();
        if secret.is_empty() || secret.len() > 256 || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(invalid("the secret access key is missing or not valid"));
        }
        Ok(S3Credentials {
            access_key_id: key_id.to_owned(),
            secret_access_key: self.secret_access_key,
        })
    }
}

fn invalid(message: &str) -> AppError {
    AppError::InvalidInput(message.to_owned())
}

/// `http(s)://host[:port]`, lowercased, without a trailing slash. No user
/// info, path, query or fragment. Which hosts and schemes may be reached is
/// the provider's endpoint policy.
pub fn validate_endpoint(value: &str) -> AppResult<String> {
    let lower = value.trim_end_matches('/').to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(|| invalid("the endpoint must start with https:// (or http:// where allowed)"))?;
    if rest.is_empty() || rest.len() > 255 {
        return Err(invalid("the endpoint has no host"));
    }
    let (host, port) = match rest.strip_prefix('[') {
        Some(v6) => {
            let (addr, after) = v6
                .split_once(']')
                .ok_or_else(|| invalid("the endpoint host is not valid"))?;
            if addr.parse::<std::net::Ipv6Addr>().is_err() {
                return Err(invalid("the endpoint host is not valid"));
            }
            (addr, after.strip_prefix(':'))
        }
        None => match rest.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (rest, None),
        },
    };
    let host_ok = !host.is_empty()
        && (host.contains(':')
            || host
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-'));
    if !host_ok {
        return Err(invalid("the endpoint must be a scheme and a host, without a path"));
    }
    if let Some(port) = port
        && !port.parse::<u16>().is_ok_and(|p| p > 0)
    {
        return Err(invalid("the endpoint port is not valid"));
    }
    Ok(lower)
}

/// S3 bucket naming rules: 3–63 characters, lowercase letters, digits, `.`
/// and `-`, starting and ending with a letter or digit.
pub fn validate_bucket(bucket: &str) -> AppResult<String> {
    let ok = (3..=63).contains(&bucket.len())
        && bucket
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && bucket.starts_with(|c: char| c.is_ascii_alphanumeric())
        && bucket.ends_with(|c: char| c.is_ascii_alphanumeric())
        && !bucket.contains("..");
    if !ok {
        return Err(invalid(
            "the bucket name must have 3 to 63 lowercase letters, digits, '.' or '-'",
        ));
    }
    Ok(bucket.to_owned())
}

/// A key prefix: no leading `/`, no empty, `.` or `..` segments, no control
/// characters, at most 512 bytes; ends with `/` unless empty.
pub fn validate_prefix(prefix: &str) -> AppResult<String> {
    let trimmed = prefix.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let ok = trimmed.len() <= 512
        && !trimmed.chars().any(char::is_control)
        && trimmed.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
    if !ok {
        return Err(invalid("the prefix must be a path like 'photos/family'"));
    }
    Ok(format!("{trimmed}/"))
}

/// Storage the operator of a cloud installation provides to a tenant
/// (ADR 0065): a prefix of a bucket, with a key that may reach only that
/// prefix. Each library that uses it gets managed storage below
/// `<prefix>/<library id>/`. The key is kept by the server and never shown.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvidedStorage {
    /// `http(s)://host[:port]`; empty for AWS.
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub region: String,
    pub bucket: String,
    /// The tenant's prefix, e.g. `tenants/familie-muster`.
    pub prefix: String,
    #[serde(default)]
    pub path_style: Option<bool>,
    pub access_key_id: String,
    pub secret_access_key: Secret,
}

/// Quotas and usage of the provided storage (ADR 0066), as administrators
/// see them; limits of `None` are unlimited.
#[derive(Debug, Clone, Copy, Serialize, ToSchema, PartialEq, Eq)]
pub struct ProvidedQuota {
    pub storage_bytes_limit: Option<u64>,
    /// Measured at the provider; `None` until the first measurement.
    pub stored_bytes: Option<u64>,
    pub requests_per_day_limit: Option<u64>,
    /// Requests to the provided storage today (UTC).
    pub requests_today: u64,
}

impl ProvidedStorage {
    /// The request for the managed storage of `library` below the prefix.
    pub fn request_for(&self, library: LibraryId, display_name: Option<String>) -> S3RootRequest {
        S3RootRequest {
            display_name,
            endpoint: self.endpoint.clone(),
            region: self.region.clone(),
            bucket: self.bucket.clone(),
            prefix: format!("{}/{library}", self.prefix.trim().trim_matches('/')),
            path_style: self.path_style,
            access_key_id: self.access_key_id.clone(),
            secret_access_key: self.secret_access_key.clone(),
            managed: true,
        }
    }

    /// The connection and key of the provided storage as a whole (for
    /// measuring it, ADR 0066).
    pub fn connection(&self) -> AppResult<(S3Connection, S3Credentials)> {
        let (connection, credentials, _) = self.request_for(LibraryId::new(), None).validate("provided")?;
        Ok((connection, credentials))
    }

    /// Checks the settings; returns the normalized endpoint, which the
    /// installation's endpoint policy does not apply to: the operator chose it.
    pub fn check(&self) -> AppResult<Option<String>> {
        if validate_prefix(&self.prefix)?.is_empty() {
            return Err(invalid("provided storage needs a prefix of its own for each tenant"));
        }
        let (connection, _, _) = self.request_for(LibraryId::new(), None).validate("check")?;
        Ok(connection.endpoint)
    }
}

impl App {
    /// Offers storage provided by the operator (ADR 0065); set once, when the
    /// host builds the application.
    pub fn set_provided_storage(&self, provided: ProvidedStorage) {
        let _ = self.inner.provided_storage.set(provided);
    }

    /// Whether this installation provides storage.
    pub fn provides_storage(&self) -> bool {
        self.inner.provided_storage.get().is_some()
    }

    /// Quotas and usage of the provided storage (ADR 0066).
    pub fn provided_quota(&self) -> Option<ProvidedQuota> {
        self.inner.storage.provided_quota()
    }

    /// Gives `library` managed storage in the provided storage (ADR 0065):
    /// below the tenant's prefix, in a prefix of the library's own.
    pub async fn add_provided_root(&self, library: LibraryId, display_name: Option<String>) -> AppResult<StorageRoot> {
        let provided = self
            .inner
            .provided_storage
            .get()
            .cloned()
            .ok_or_else(|| AppError::Unsupported("this installation provides no storage".into()))?;
        let name = display_name.filter(|n| !n.trim().is_empty());
        self.add_s3_root(library, provided.request_for(library, name)).await
    }

    /// Adds a bucket or a prefix of it as a read-only root of `library`
    /// (STO-02, ADR 0047). The provider checks that the endpoint is allowed
    /// and the objects can be listed, then keeps the credentials in its secret
    /// store; the catalog keeps only the connection.
    pub async fn add_s3_root(&self, library: LibraryId, request: S3RootRequest) -> AppResult<StorageRoot> {
        self.require_library(library).await?;
        let id = StorageRootId::new();
        let managed = request.managed;
        let (connection, credentials, display_name) = request.validate(&id.to_string())?;
        for root in self.inner.catalog.list_storage_roots(library).await? {
            if let Some(other) = &root.connection
                && connection.overlaps(other)
            {
                return Err(AppError::Conflict(format!(
                    "this bucket or prefix overlaps with '{}'; objects would be cataloged twice",
                    root.display_name
                )));
            }
        }
        let storage: &dyn StorageProvider = self.inner.storage.as_ref();
        storage.connect_s3(&connection, &credentials).await?;
        let root = StorageRoot {
            id,
            library_id: library,
            provider: crate::model::ProviderKind::S3,
            location: connection.location(),
            display_name,
            access_mode: if managed {
                AccessMode::ReadWrite
            } else {
                AccessMode::ReadOnly
            },
            availability: Availability::Online,
            created_at: OffsetDateTime::now_utc(),
            last_scan_at: None,
            scan_filter: imgstow_domain::ScanFilter::default(),
            auto_scan_minutes: None,
            connection: Some(connection.clone()),
        };
        let prepared = if managed {
            storage.prepare_managed_root(&root).await
        } else {
            Ok(())
        };
        if let Err(e) = match prepared {
            Ok(()) => self.inner.catalog.insert_storage_root(&root).await,
            Err(e) => Err(e),
        } {
            let _ = storage.forget_credentials(&connection.credential_id).await;
            return Err(e);
        }
        self.inner
            .catalog
            .append_audit(
                "storage_root.add",
                &root.id.to_string(),
                json!({
                    "library": library.to_string(),
                    "provider": "s3",
                    "access_mode": if managed { "read_write" } else { "read_only" },
                    "endpoint": connection.endpoint,
                    "bucket": connection.bucket,
                    "prefix": connection.prefix,
                }),
            )
            .await?;
        Ok(root)
    }

    /// Replaces the credentials of an S3 root (ADR 0061): after a restore,
    /// which leaves them out, or when a key was rotated. The provider checks
    /// that the objects can be listed with them before keeping them.
    pub async fn set_s3_credentials(
        &self,
        root_id: StorageRootId,
        request: S3CredentialsRequest,
    ) -> AppResult<StorageRoot> {
        let root = self.require_root(root_id).await?;
        let Some(connection) = root.connection.clone() else {
            return Err(AppError::InvalidInput("this storage has no credentials".into()));
        };
        let credentials = request.validate()?;
        self.inner.storage.connect_s3(&connection, &credentials).await?;
        self.inner
            .catalog
            .append_audit("storage_root.credentials", &root_id.to_string(), json!({}))
            .await?;
        Ok(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> S3RootRequest {
        S3RootRequest {
            display_name: None,
            endpoint: Some("HTTPS://S3.Example.ch:9000/".into()),
            region: String::new(),
            bucket: "family-photos".into(),
            prefix: "/2024/summer/".into(),
            path_style: None,
            access_key_id: "AKIDEXAMPLE".into(),
            secret_access_key: Secret::new("wJalrXUtnFEMI/K7MDENG"),
            managed: false,
        }
    }

    #[test]
    fn requests_are_normalized() {
        let (c, creds, name) = request().validate("cred-1").unwrap();
        assert_eq!(c.endpoint.as_deref(), Some("https://s3.example.ch:9000"));
        assert_eq!(
            (c.region.as_str(), c.prefix.as_str(), c.path_style),
            ("us-east-1", "2024/summer/", true)
        );
        assert_eq!(c.location(), "https://s3.example.ch:9000/family-photos/2024/summer/");
        assert_eq!(c.key("a/b.jpg"), "2024/summer/a/b.jpg");
        assert_eq!(name, "family-photos/2024/summer");
        assert!(!format!("{creds:?}").contains("wJalr"), "the secret is never printed");
        let aws = S3RootRequest {
            endpoint: None,
            prefix: String::new(),
            ..request()
        };
        let (c, _, _) = aws.validate("cred-2").unwrap();
        assert_eq!((c.location().as_str(), c.path_style), ("s3://family-photos/", false));
    }

    #[test]
    fn bad_input_is_refused() {
        for endpoint in [
            "ftp://host",
            "https://",
            "https://user:pw@host",
            "https://host/path",
            "https://host:0",
            "https://host:99999",
            "https://ho st",
            "https://host?x=1",
        ] {
            let r = S3RootRequest {
                endpoint: Some(endpoint.into()),
                ..request()
            };
            assert!(r.validate("c").is_err(), "{endpoint}");
        }
        assert!(validate_endpoint("https://[::1]:9000").is_ok());
        for bucket in ["ab", "Bad", "-bucket", "bucket-", "a..b", "with_underscore"] {
            assert!(validate_bucket(bucket).is_err(), "{bucket}");
        }
        for prefix in ["a/../b", "a//b", "./a", "a\nb"] {
            assert!(validate_prefix(prefix).is_err(), "{prefix:?}");
        }
        let r = S3RootRequest {
            secret_access_key: Secret::new(""),
            ..request()
        };
        assert!(r.validate("c").is_err());
    }

    #[test]
    fn prefixes_overlap_within_one_bucket_only() {
        let (a, _, _) = request().validate("a").unwrap();
        let mut b = a.clone();
        b.prefix = "2024/".into();
        assert!(a.overlaps(&b));
        b.prefix = "2025/".into();
        assert!(!a.overlaps(&b));
        b.prefix = String::new();
        assert!(a.overlaps(&b), "the whole bucket holds every prefix");
        b.bucket = "other".into();
        assert!(!a.overlaps(&b));
    }
}
