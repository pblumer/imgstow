//! An S3 server inside the test process (feature `test-server`): `s3s-fs`
//! serving a temporary folder on a free local port, with one access key. For
//! contract and integration tests only; never part of a release build.
//!
//! Faults can be injected: the next requests (of one operation, or any) are
//! answered with `503 SlowDown`, as a busy service does (M4 robustness).
//!
//! Further keys can be limited to a prefix, as a provider's access policy
//! limits the key of each tenant (ADR 0065): such a key reaches only objects
//! below its prefix and lists only within it; everything else is
//! `AccessDenied`.

use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::primitives::ByteStream;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

/// Requests counted and faults injected by the test server.
#[derive(Clone, Default)]
struct Faults {
    passes: Arc<AtomicU32>,
    failures: Arc<AtomicU32>,
    operation: Arc<Mutex<Option<String>>>,
    requests: Arc<AtomicU64>,
    refused: Arc<AtomicU64>,
    keys: KeyStore,
}

/// A key the server accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestKey {
    pub secret: String,
    /// The only prefix the key reaches; `None`: everything.
    pub prefix: Option<String>,
}

/// The keys the server accepts, by access key; they can be replaced while
/// it runs.
#[derive(Clone, Default)]
pub struct KeyStore(Arc<RwLock<HashMap<String, TestKey>>>);

impl KeyStore {
    pub fn replace(&self, keys: HashMap<String, TestKey>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = keys;
    }

    pub fn insert(&self, access: &str, key: TestKey) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(access.to_owned(), key);
    }

    fn get(&self, access: &str) -> Option<TestKey> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).get(access).cloned()
    }
}

#[async_trait::async_trait]
impl s3s::auth::S3Auth for KeyStore {
    async fn get_secret_key(&self, access_key: &str) -> s3s::S3Result<s3s::auth::SecretKey> {
        match self.get(access_key) {
            Some(key) => Ok(key.secret.into()),
            None => Err(s3s::s3_error!(InvalidAccessKeyId, "unknown access key")),
        }
    }
}

/// The value of a query parameter, percent-decoded.
fn query_value(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then(|| percent_decode(value))
    })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let escaped = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match escaped {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Faults {
    /// Whether a key limited to `prefix` may make this request.
    fn within(prefix: &str, cx: &s3s::access::S3AccessContext<'_>) -> bool {
        match cx.s3_path() {
            s3s::path::S3Path::Root => false,
            s3s::path::S3Path::Bucket { .. } => {
                let query = cx.uri().query().unwrap_or("");
                match cx.s3_op().name() {
                    "ListObjectsV2" | "ListObjects" => {
                        query_value(query, "prefix").is_some_and(|p| p.starts_with(prefix))
                    }
                    "HeadBucket" | "GetBucketLocation" => true,
                    _ => false,
                }
            }
            s3s::path::S3Path::Object { key, .. } => {
                key.starts_with(prefix) && !cx.headers().contains_key("x-amz-copy-source")
            }
        }
    }
}

#[async_trait::async_trait]
impl s3s::access::S3Access for Faults {
    async fn check(&self, cx: &mut s3s::access::S3AccessContext<'_>) -> s3s::S3Result<()> {
        let Some(credentials) = cx.credentials() else {
            return Err(s3s::s3_error!(AccessDenied, "Signature is required"));
        };
        let key = self.keys.get(&credentials.access_key);
        if let Some(prefix) = key.and_then(|k| k.prefix)
            && !Self::within(&prefix, cx)
        {
            return Err(s3s::s3_error!(AccessDenied, "this key reaches only its own prefix"));
        }
        self.requests.fetch_add(1, Ordering::SeqCst);
        let only = self.operation.lock().expect("faults").clone();
        let matches = only.as_deref().is_none_or(|op| op == cx.s3_op().name());
        let passed = matches
            && self
                .passes
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
        if matches
            && !passed
            && self
                .failures
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
        {
            self.refused.fetch_add(1, Ordering::SeqCst);
            return Err(s3s::s3_error!(SlowDown, "injected fault"));
        }
        Ok(())
    }
}

pub const ACCESS_KEY: &str = "test-access-key";
pub const SECRET_KEY: &str = "test-secret-key-1234567890";

/// How to start a server that is not a throw-away one.
pub struct ServerOptions {
    pub bind: SocketAddr,
    /// Where the buckets are kept; `None`: a temporary folder.
    pub dir: Option<PathBuf>,
    pub keys: KeyStore,
}

/// A running test server; stops when dropped.
pub struct TestServer {
    pub addr: SocketAddr,
    faults: Faults,
    stop: CancellationToken,
    _dir: Option<tempfile::TempDir>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl TestServer {
    pub async fn start() -> Self {
        Self::start_with_keys(&[]).await
    }

    /// Starts with further keys `(access key, secret key, prefix)`, each
    /// limited to its prefix; the test key reaches everything.
    pub async fn start_with_keys(keys: &[(&str, &str, &str)]) -> Self {
        let store = KeyStore::default();
        store.insert(
            ACCESS_KEY,
            TestKey {
                secret: SECRET_KEY.into(),
                prefix: None,
            },
        );
        for (access, secret, prefix) in keys {
            store.insert(
                access,
                TestKey {
                    secret: (*secret).into(),
                    prefix: Some((*prefix).into()),
                },
            );
        }
        Self::start_with(ServerOptions {
            bind: ([127, 0, 0, 1], 0).into(),
            dir: None,
            keys: store,
        })
        .await
        .expect("test server")
    }

    /// Starts with the given address, folder and keys.
    pub async fn start_with(options: ServerOptions) -> std::io::Result<Self> {
        use hyper_util::rt::{TokioExecutor, TokioIo};
        let (temporary, root) = match options.dir {
            Some(dir) => (None, dir),
            None => {
                let dir = tempfile::tempdir()?;
                let root = dir.path().to_path_buf();
                (Some(dir), root)
            }
        };
        let fs = s3s_fs::FileSystem::new(&root).map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        let mut builder = s3s::service::S3ServiceBuilder::new(fs);
        builder.set_auth(options.keys.clone());
        let faults = Faults {
            keys: options.keys,
            ..Faults::default()
        };
        builder.set_access(faults.clone());
        let service = builder.build();
        let listener = tokio::net::TcpListener::bind(options.bind).await?;
        let addr = listener.local_addr()?;
        let stop = CancellationToken::new();
        let stopped = stop.clone();
        tokio::spawn(async move {
            let http = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
            loop {
                let socket = tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok((socket, _)) => socket,
                        Err(_) => continue,
                    },
                    () = stopped.cancelled() => return,
                };
                let conn = http
                    .serve_connection(TokioIo::new(socket), service.clone())
                    .into_owned();
                let stopped = stopped.clone();
                tokio::spawn(async move {
                    tokio::select! {
                        _ = conn => {}
                        () = stopped.cancelled() => {}
                    }
                });
            }
        });
        Ok(Self {
            addr,
            faults,
            stop,
            _dir: temporary,
        })
    }

    /// Answers the next `count` requests with `503 SlowDown`; with
    /// `operation` (an S3 operation name such as `PutObject`), only requests
    /// of that operation. `fail_next(None, 0)` ends the faults.
    pub fn fail_next(&self, operation: Option<&str>, count: u32) {
        self.fail_after(operation, 0, count);
    }

    /// Like [`fail_next`](Self::fail_next), after `pass` matching requests
    /// were answered normally.
    pub fn fail_after(&self, operation: Option<&str>, pass: u32, count: u32) {
        *self.faults.operation.lock().expect("faults") = operation.map(str::to_owned);
        self.faults.passes.store(pass, Ordering::SeqCst);
        self.faults.failures.store(count, Ordering::SeqCst);
    }

    /// Requests that reached the server (signed), and those refused by a fault.
    pub fn requests(&self) -> (u64, u64) {
        (
            self.faults.requests.load(Ordering::SeqCst),
            self.faults.refused.load(Ordering::SeqCst),
        )
    }

    pub fn endpoint(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// A plain SDK client with the test key, to set up buckets and objects.
    pub fn client(&self) -> Client {
        self.client_as(ACCESS_KEY, SECRET_KEY)
    }

    /// A plain SDK client with the given key.
    pub fn client_as(&self, access: &str, secret: &str) -> Client {
        use aws_smithy_http_client::tls;
        let config = aws_sdk_s3::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new("us-east-1"))
            .credentials_provider(Credentials::new(access, secret, None, None, "test"))
            .endpoint_url(self.endpoint())
            .force_path_style(true)
            .http_client(
                aws_smithy_http_client::Builder::new()
                    .tls_provider(tls::Provider::Rustls(tls::rustls_provider::CryptoMode::Ring))
                    .build_https(),
            )
            .build();
        Client::from_conf(config)
    }

    pub async fn create_bucket(&self, bucket: &str) {
        self.client()
            .create_bucket()
            .bucket(bucket)
            .send()
            .await
            .expect("bucket");
    }

    pub async fn put(&self, bucket: &str, key: &str, bytes: &[u8]) {
        self.client()
            .put_object()
            .bucket(bucket)
            .key(key)
            .body(ByteStream::from(bytes.to_vec()))
            .send()
            .await
            .expect("object");
    }
}
