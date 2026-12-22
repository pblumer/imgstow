//! Request guards for a local or self-hosted API.
//!
//! Two ways to sign in (see the threat model and ADR 0054):
//! - **Access key** (desktop): a random key is created by the host and
//!   exchanged once for a session cookie; sessions live in memory.
//! - **Accounts** (server): user name and password, sessions kept in the
//!   catalog as hashes; the first administrator is created once with a
//!   setup token the host prints. Failed sign-ins are limited per address
//!   and per account.
//!
//! The cookie is `HttpOnly` and `SameSite=Strict`; state-changing
//! requests additionally need a custom header (which forces a CORS preflight
//! that this API never answers) and, when the browser sends one, an allowed
//! `Origin`. Every request must carry an allowed `Host` header, which defeats
//! DNS rebinding against the loopback listener. There is no CORS layer, so
//! cross-origin reads are denied by the browser.
//!
//! A server reachable from other machines also limits how many requests each
//! client address may make (ADR 0071, [`crate::request_limit`]).

use crate::error::ApiError;
use crate::request_limit::{RequestBuckets, RequestLimit};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use imgstow_application::accounts::{Actor, SessionPolicy, User};
use imgstow_domain::SessionId;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

/// Name of the header every state-changing request must carry (value `1`).
pub const REQUEST_HEADER: &str = "x-imgstow-request";
/// The API version a client was built for, `<major>.<revision>` (ADR 0059).
pub const API_HEADER: &str = "x-imgstow-api";
pub const SESSION_COOKIE: &str = "imgstow_session";
/// Cookie of a visitor who opened a share link (ADR 0057).
pub const SHARE_COOKIE: &str = "imgstow_share";

const MAX_SESSIONS: usize = 64;
const LOGIN_FAILURE_WINDOW: Duration = Duration::from_secs(60);
const MAX_LOGIN_FAILURES: usize = 10;
/// Failed sign-ins (and setup attempts) one address may make in the window.
const MAX_ADDRESS_FAILURES: usize = 20;
const ADDRESS_FAILURE_WINDOW: Duration = Duration::from_secs(5 * 60);
/// Failed sign-ins to one account in the window, from anywhere.
const MAX_ACCOUNT_FAILURES: usize = 10;
const ACCOUNT_FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Addresses and accounts remembered by the limits at most.
const MAX_THROTTLED_KEYS: usize = 10_000;

/// Secret that grants a session. 256 random bits, shown as 64 hex digits.
#[derive(Clone)]
pub struct AccessKey {
    digest: [u8; 32],
    plain: Arc<str>,
}

impl AccessKey {
    pub const MIN_LEN: usize = 32;

    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        rand::fill(&mut bytes);
        let plain = hex::encode(bytes);
        Self {
            digest: Sha256::digest(plain.as_bytes()).into(),
            plain: plain.into(),
        }
    }

    /// Uses an operator-provided key (for example from an environment variable).
    pub fn from_secret(secret: &str) -> Result<Self, String> {
        let secret = secret.trim();
        if secret.chars().count() < Self::MIN_LEN {
            return Err(format!(
                "the access key must be at least {} characters long",
                Self::MIN_LEN
            ));
        }
        Ok(Self {
            digest: Sha256::digest(secret.as_bytes()).into(),
            plain: secret.into(),
        })
    }

    /// The key itself, for printing a login link to the operator.
    pub fn expose_secret(&self) -> &str {
        &self.plain
    }

    /// Constant-time comparison (of digests, so the length does not leak).
    pub fn verify(&self, candidate: &str) -> bool {
        let candidate: [u8; 32] = Sha256::digest(candidate.as_bytes()).into();
        self.digest.ct_eq(&candidate).into()
    }
}

impl fmt::Debug for AccessKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessKey(<redacted>)")
    }
}

/// How people sign in.
#[derive(Debug, Clone)]
pub enum AuthMode {
    /// Desktop: one access key handed over by the host.
    AccessKey(AccessKey),
    /// Server: accounts. `setup_token` creates the first administrator
    /// while the server has no account.
    Accounts {
        setup_token: Option<AccessKey>,
        policy: SessionPolicy,
    },
}

#[derive(Debug, Clone)]
pub struct SecurityConfig {
    pub auth: AuthMode,
    /// Accepted `Host` header values, compared case-insensitively, e.g. `127.0.0.1:8787`.
    pub allowed_hosts: Vec<String>,
    /// Accepted `Origin` values on state-changing requests, e.g. `http://127.0.0.1:8787`.
    pub allowed_origins: Vec<String>,
    /// Adds `Secure` to the session cookie. Required behind TLS.
    pub secure_cookies: bool,
    /// Peers whose `X-Forwarded-For` names the client (a reverse proxy on a
    /// known address, ADR 0058); the limits on failed sign-ins then count
    /// per client instead of per proxy.
    pub trusted_proxies: Vec<IpAddr>,
    /// Access-key sessions expire after this much inactivity.
    pub session_idle_timeout: Duration,
    /// Requests per client address (ADR 0071); `None`: no limit. Clients on
    /// this machine (loopback) are never limited.
    pub request_limit: Option<RequestLimit>,
}

impl SecurityConfig {
    /// Configuration for a listener bound to a loopback address. Accepts the
    /// literal address and `localhost` with the bound port.
    pub fn loopback(addr: SocketAddr, access_key: AccessKey) -> Self {
        let port = addr.port();
        // Listening on every interface: local requests name 127.0.0.1.
        let literal = match addr {
            SocketAddr::V4(v4) if v4.ip().is_unspecified() => "127.0.0.1".to_owned(),
            SocketAddr::V6(v6) if v6.ip().is_unspecified() => "[::1]".to_owned(),
            SocketAddr::V4(v4) => v4.ip().to_string(),
            SocketAddr::V6(v6) => format!("[{}]", v6.ip()),
        };
        let hosts = vec![format!("{literal}:{port}"), format!("localhost:{port}")];
        let origins = hosts.iter().map(|h| format!("http://{h}")).collect();
        Self {
            auth: AuthMode::AccessKey(access_key),
            allowed_hosts: hosts,
            allowed_origins: origins,
            secure_cookies: false,
            trusted_proxies: Vec::new(),
            session_idle_timeout: Duration::from_secs(7 * 24 * 3600),
            request_limit: None,
        }
    }

    /// Serves the HTTPS address people use (ADR 0058): its host and origin
    /// are accepted besides the local ones, cookies get `Secure` and
    /// responses `Strict-Transport-Security`. With built-in TLS the local
    /// origins are HTTPS too. Requests per client address are limited by
    /// [`RequestLimit::DEFAULT`] (see [`Self::with_request_limit`]).
    #[must_use]
    pub fn with_public_address(mut self, address: &PublicAddress, tls: bool, trusted_proxies: Vec<IpAddr>) -> Self {
        if tls {
            self.allowed_origins = self.allowed_hosts.iter().map(|h| format!("https://{h}")).collect();
        }
        if !self.allowed_hosts.contains(&address.host) {
            self.allowed_hosts.push(address.host.clone());
            self.allowed_origins.push(address.origin());
        }
        self.secure_cookies = true;
        self.trusted_proxies = trusted_proxies;
        self.request_limit = Some(RequestLimit::DEFAULT);
        self
    }

    /// Limits requests per client address (ADR 0071); `None` turns the limit
    /// off, for a server whose reverse proxy limits requests itself.
    #[must_use]
    pub fn with_request_limit(mut self, limit: Option<RequestLimit>) -> Self {
        self.request_limit = limit;
        self
    }

    /// Signs in with accounts instead of the access key (server).
    #[must_use]
    pub fn with_accounts(mut self, setup_token: Option<AccessKey>, policy: SessionPolicy) -> Self {
        self.auth = AuthMode::Accounts { setup_token, policy };
        self
    }
}

/// The HTTPS address a server is reached at, e.g. `https://photos.example`
/// (ADR 0058): scheme `https`, a host and optionally a port, nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicAddress {
    /// As browsers send it in `Host`: `photos.example` or `photos.example:8443`.
    pub host: String,
}

impl PublicAddress {
    pub fn parse(value: &str) -> Result<Self, String> {
        let rest = value
            .trim()
            .strip_prefix("https://")
            .ok_or_else(|| format!("{value}: the public address must start with https://"))?;
        let host = rest.strip_suffix('/').unwrap_or(rest).to_ascii_lowercase();
        let valid = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
        if !valid {
            return Err(format!(
                "{value}: the public address is https:// with a host name and an optional port, without a path"
            ));
        }
        // The default port is not part of the Host header.
        let host = host.strip_suffix(":443").map_or(host.clone(), str::to_owned);
        Ok(Self { host })
    }

    pub fn origin(&self) -> String {
        format!("https://{}", self.host)
    }
}

/// Who a request is from, for the handlers (inserted by [`require_session`]).
#[derive(Debug, Clone)]
pub struct Identity {
    pub actor: Actor,
    /// The account and the session (accounts only).
    pub user: Option<User>,
    pub session: Option<SessionId>,
}

/// Failures per key (an address or an account) in a sliding window.
struct Throttle {
    window: Duration,
    max: usize,
    failures: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Throttle {
    fn new(window: Duration, max: usize) -> Self {
        Self {
            window,
            max,
            failures: Mutex::new(HashMap::new()),
        }
    }

    fn blocked(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut failures = self.failures.lock().unwrap_or_else(|p| p.into_inner());
        let Some(times) = failures.get_mut(key) else {
            return false;
        };
        while times.front().is_some_and(|t| now.duration_since(*t) > self.window) {
            times.pop_front();
        }
        if times.is_empty() {
            failures.remove(key);
            return false;
        }
        times.len() >= self.max
    }

    fn fail(&self, key: &str) {
        let now = Instant::now();
        let mut failures = self.failures.lock().unwrap_or_else(|p| p.into_inner());
        if failures.len() >= MAX_THROTTLED_KEYS && !failures.contains_key(key) {
            let window = self.window;
            failures.retain(|_, times| times.back().is_some_and(|t| now.duration_since(*t) <= window));
            if failures.len() >= MAX_THROTTLED_KEYS {
                // Under a flood of addresses: forget the oldest keys.
                let oldest = failures
                    .iter()
                    .min_by_key(|(_, times)| times.back().copied())
                    .map(|(k, _)| k.clone());
                if let Some(oldest) = oldest {
                    failures.remove(&oldest);
                }
            }
        }
        let times = failures.entry(key.to_owned()).or_default();
        times.push_back(now);
        while times.len() > self.max {
            times.pop_front();
        }
    }
}

/// In-memory session store. Sessions do not survive a restart; the host
/// creates a new access key per start (desktop) or prints a fresh link.
pub struct Sessions {
    config: SecurityConfig,
    /// The application, for the map tile origin the page may load images from.
    app: Option<imgstow_application::App>,
    /// SHA-256 of the session token -> last use.
    active: Mutex<HashMap<[u8; 32], Instant>>,
    failures: Mutex<VecDeque<Instant>>,
    /// The setup token while the server has no account.
    setup_token: Mutex<Option<AccessKey>>,
    by_address: Throttle,
    by_account: Throttle,
    requests: Option<RequestBuckets>,
}

pub enum LoginError {
    InvalidKey,
    TooManyAttempts,
}

impl Sessions {
    pub fn new(config: SecurityConfig) -> Self {
        let setup_token = match &config.auth {
            AuthMode::Accounts { setup_token, .. } => setup_token.clone(),
            AuthMode::AccessKey(_) => None,
        };
        let requests = config.request_limit.map(RequestBuckets::new);
        Self {
            config,
            requests,
            app: None,
            active: Mutex::new(HashMap::new()),
            failures: Mutex::new(VecDeque::new()),
            setup_token: Mutex::new(setup_token),
            by_address: Throttle::new(ADDRESS_FAILURE_WINDOW, MAX_ADDRESS_FAILURES),
            by_account: Throttle::new(ACCOUNT_FAILURE_WINDOW, MAX_ACCOUNT_FAILURES),
        }
    }

    /// Takes a request from the client's bucket, or the `429` to answer
    /// (ADR 0071). Clients on this machine and unknown clients pass.
    fn over_request_limit(&self, client: ClientAddr) -> Option<Response> {
        let requests = self.requests.as_ref()?;
        let address = client.0.filter(|ip| !ip.to_canonical().is_loopback())?;
        let wait = requests.take(address).err()?;
        let mut response = ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_requests",
            "too many requests from this address; try again shortly",
        )
        .into_response();
        let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        if let Ok(value) = HeaderValue::from_str(&seconds.max(1).to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        Some(response)
    }

    /// The session policy when the server uses accounts.
    pub fn accounts(&self) -> Option<SessionPolicy> {
        match &self.config.auth {
            AuthMode::Accounts { policy, .. } => Some(*policy),
            AuthMode::AccessKey(_) => None,
        }
    }

    /// Whether `candidate` is the (still unused) setup token.
    pub fn setup_token_matches(&self, candidate: &str) -> bool {
        self.setup_token
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .is_some_and(|t| t.verify(candidate))
    }

    /// The setup token cannot be used again.
    pub fn consume_setup_token(&self) {
        *self.setup_token.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Whether sign-in attempts from `address`, or for `account`, are
    /// refused for now after too many failures.
    pub fn throttled(&self, address: &str, account: Option<&str>) -> bool {
        self.by_address.blocked(address) || account.is_some_and(|a| self.by_account.blocked(a))
    }

    pub fn record_failure(&self, address: &str, account: Option<&str>) {
        self.by_address.fail(address);
        if let Some(account) = account {
            self.by_account.fail(account);
        }
    }

    /// The identity of a session token, if it is valid.
    pub async fn identify(&self, token: &str) -> Result<Option<Identity>, ApiError> {
        match (self.accounts(), &self.app) {
            (None, _) => Ok(self.touch(token).then_some(Identity {
                actor: Actor::Local,
                user: None,
                session: None,
            })),
            (Some(policy), Some(app)) => Ok(app.authenticate(token, policy).await?.map(|(user, session)| Identity {
                actor: Actor::User {
                    id: user.id,
                    admin: user.is_admin,
                },
                user: Some(user),
                session: Some(session),
            })),
            (Some(_), None) => Err(ApiError::from(imgstow_application::AppError::Internal(
                "accounts need the application".into(),
            ))),
        }
    }

    pub fn with_app(mut self, app: imgstow_application::App) -> Self {
        self.app = Some(app);
        self
    }

    pub fn config(&self) -> &SecurityConfig {
        &self.config
    }

    /// Exchanges the access key for a new session token.
    pub fn login(&self, key: &str) -> Result<String, LoginError> {
        let AuthMode::AccessKey(access_key) = &self.config.auth else {
            return Err(LoginError::InvalidKey);
        };
        let now = Instant::now();
        let mut failures = self.failures.lock().unwrap_or_else(|p| p.into_inner());
        while failures
            .front()
            .is_some_and(|t| now.duration_since(*t) > LOGIN_FAILURE_WINDOW)
        {
            failures.pop_front();
        }
        if failures.len() >= MAX_LOGIN_FAILURES {
            return Err(LoginError::TooManyAttempts);
        }
        if !access_key.verify(key) {
            failures.push_back(now);
            return Err(LoginError::InvalidKey);
        }
        drop(failures);

        let mut bytes = [0u8; 32];
        rand::fill(&mut bytes);
        let token = hex::encode(bytes);
        let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        let idle = self.config.session_idle_timeout;
        active.retain(|_, last| now.duration_since(*last) <= idle);
        if active.len() >= MAX_SESSIONS
            && let Some(oldest) = active.iter().min_by_key(|(_, last)| **last).map(|(k, _)| *k)
        {
            active.remove(&oldest);
        }
        active.insert(digest(&token), now);
        Ok(token)
    }

    /// Checks a token and extends its idle timeout.
    pub fn touch(&self, token: &str) -> bool {
        let now = Instant::now();
        let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        let key = digest(token);
        match active.get_mut(&key) {
            Some(last) if now.duration_since(*last) <= self.config.session_idle_timeout => {
                *last = now;
                true
            }
            Some(_) => {
                active.remove(&key);
                false
            }
            None => false,
        }
    }

    pub fn logout(&self, token: &str) {
        self.active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&digest(token));
    }

    pub fn session_cookie(&self, token: &str) -> HeaderValue {
        let max_age = match self.accounts() {
            Some(policy) => u64::try_from(policy.absolute.whole_seconds()).unwrap_or(0),
            None => self.config.session_idle_timeout.as_secs(),
        };
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
        ))
        .unwrap_or_else(|_| HeaderValue::from_static(""))
    }

    /// Cookie holding a share link's token for the shared routes only
    /// (ADR 0057); it lasts at most `max_age` seconds.
    pub fn share_cookie(&self, token: &str, max_age: i64) -> HeaderValue {
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{SHARE_COOKIE}={token}; Path=/api/v1/shared; HttpOnly; SameSite=Strict; Max-Age={}{secure}",
            max_age.max(0)
        ))
        .unwrap_or_else(|_| HeaderValue::from_static(""))
    }

    pub fn clear_share_cookie(&self) -> HeaderValue {
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{SHARE_COOKIE}=; Path=/api/v1/shared; HttpOnly; SameSite=Strict; Max-Age=0{secure}"
        ))
        .unwrap_or_else(|_| HeaderValue::from_static(""))
    }

    pub fn clear_cookie(&self) -> HeaderValue {
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}"
        ))
        .unwrap_or_else(|_| HeaderValue::from_static(""))
    }
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Session token from the request's cookies, if any.
pub fn session_token(headers: &HeaderMap) -> Option<String> {
    cookie(headers, SESSION_COOKIE)
}

/// A cookie's value from the request, if any.
pub fn cookie(headers: &HeaderMap, wanted: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == wanted)
        .map(|(_, value)| value.to_owned())
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Outer guard for every request: Host allow-list, CSRF checks for state-changing
/// API calls and protective response headers.
pub async fn guard(State(sessions): State<Arc<Sessions>>, request: Request, next: Next) -> Response {
    let config = sessions.config();
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_owned)
        .or_else(|| request.uri().authority().map(|a| a.as_str().to_owned()));
    let host_ok = host.is_some_and(|h| config.allowed_hosts.iter().any(|a| a.eq_ignore_ascii_case(&h)));
    if !host_ok {
        return with_security_headers(
            ApiError::new(
                StatusCode::MISDIRECTED_REQUEST,
                "misdirected",
                "this host name is not served here",
            )
            .into_response(),
            true,
        );
    }

    // The client behind a trusted proxy, for the limits on failed attempts.
    let client = client_of(&request, &config.trusted_proxies);
    if let Some(refusal) = sessions.over_request_limit(client) {
        return with_security_headers(refusal, true);
    }
    let mut request = request;
    request.extensions_mut().insert(client);
    let is_api = request.uri().path().starts_with("/api/");
    // Health always answers, so that any client can read what is offered.
    if is_api
        && request.uri().path() != "/api/v1/health"
        && let Some(refusal) = request
            .headers()
            .get(API_HEADER)
            .and_then(|v| incompatible_client(v.to_str().unwrap_or("")))
    {
        return with_security_headers(refusal.into_response(), true);
    }
    if is_api && !is_safe(request.method()) {
        let headers = request.headers();
        if headers.get(REQUEST_HEADER).map(|v| v.as_bytes()) != Some(b"1") {
            return with_security_headers(
                ApiError::forbidden(format!("state-changing requests need the header {REQUEST_HEADER}: 1"))
                    .into_response(),
                true,
            );
        }
        if let Some(origin) = headers.get(header::ORIGIN) {
            let allowed = origin
                .to_str()
                .is_ok_and(|o| config.allowed_origins.iter().any(|a| a.eq_ignore_ascii_case(o)));
            if !allowed {
                return with_security_headers(
                    ApiError::forbidden("cross-origin request refused").into_response(),
                    true,
                );
            }
        }
    }

    let response = next.run(request).await;
    let mut response = with_security_headers(response, is_api);
    if config.secure_cookies {
        response.headers_mut().insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    // Map tiles from the provider the user chose (ADR 0040), and nothing else.
    if !is_api
        && let Some(origin) = sessions.app.as_ref().and_then(|a| a.tile_origin())
        && let Ok(value) = HeaderValue::from_str(&CONTENT_SECURITY_POLICY.replace(
            "img-src 'self' data: blob:;",
            &format!("img-src 'self' data: blob: {origin};"),
        ))
    {
        response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, value);
    }
    response
}

/// Inner guard for protected API routes: adds the [`Identity`] of the session.
pub async fn require_session(State(sessions): State<Arc<Sessions>>, mut request: Request, next: Next) -> Response {
    let Some(token) = session_token(request.headers()) else {
        return ApiError::unauthenticated().into_response();
    };
    match sessions.identify(&token).await {
        Ok(Some(identity)) => {
            request.extensions_mut().insert(identity);
            next.run(request).await
        }
        Ok(None) => ApiError::unauthenticated().into_response(),
        Err(err) => err.into_response(),
    }
}

/// The address a request came from, for the sign-in limits. Unknown when the
/// host serves without connection information (tests).
#[derive(Debug, Clone, Copy)]
pub struct ClientAddr(pub Option<IpAddr>);

impl ClientAddr {
    pub fn key(self) -> String {
        self.0.map_or_else(|| "unknown".to_owned(), |ip| ip.to_string())
    }
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for ClientAddr {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _: &S) -> Result<Self, Self::Rejection> {
        if let Some(client) = parts.extensions.get::<ClientAddr>() {
            return Ok(*client);
        }
        Ok(Self(
            parts
                .extensions
                .get::<axum::extract::ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip()),
        ))
    }
}

/// Refuses a client that needs an API this server does not offer: an
/// unknown major version, or a newer revision (ADR 0059). Older revisions
/// are served, since revisions only add.
fn incompatible_client(value: &str) -> Option<ApiError> {
    use crate::routes::{API_REVISION, API_VERSIONS};
    let offered = format!("{}.{API_REVISION}", API_VERSIONS.last().unwrap_or(&"1"));
    let refuse = |message: String| Some(ApiError::new(StatusCode::BAD_REQUEST, "incompatible_client", message));
    let Some((major, revision)) = value.trim().split_once('.') else {
        return refuse(format!("{API_HEADER} must be <major>.<revision>, e.g. {offered}"));
    };
    let Ok(revision) = revision.parse::<u32>() else {
        return refuse(format!("{API_HEADER} must be <major>.<revision>, e.g. {offered}"));
    };
    if !API_VERSIONS.contains(&major) {
        return refuse(format!(
            "this app uses API {major}, which this server does not offer (it offers {offered}); update the older of the two"
        ));
    }
    if revision > API_REVISION {
        return refuse(format!(
            "this app needs API {major}.{revision}, the server offers {offered}: update the server"
        ));
    }
    None
}

/// The connecting peer, or behind a trusted proxy the last address it added
/// to `X-Forwarded-For` (earlier entries come from the client and can be
/// forged).
fn client_of(request: &Request, trusted: &[IpAddr]) -> ClientAddr {
    let peer = request
        .extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let Some(peer) = peer else {
        return ClientAddr(None);
    };
    if !trusted.contains(&peer) {
        return ClientAddr(Some(peer));
    }
    // Only the very last entry: if it does not parse, an earlier one (from
    // the client) must not take its place.
    let forwarded = request
        .headers()
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse::<IpAddr>().ok());
    ClientAddr(Some(forwarded.unwrap_or(peer)))
}

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self'; font-src 'self'; \
     object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

fn with_security_headers(mut response: Response, is_api: bool) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    headers.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    if is_api && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}
