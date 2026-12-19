//! Request guards for a local or self-hosted API.
//!
//! M0 authentication model (see the threat model): a random access key is
//! created by the host (server or desktop) and exchanged once for a session
//! cookie. The cookie is `HttpOnly` and `SameSite=Strict`; state-changing
//! requests additionally need a custom header (which forces a CORS preflight
//! that this API never answers) and, when the browser sends one, an allowed
//! `Origin`. Every request must carry an allowed `Host` header, which defeats
//! DNS rebinding against the loopback listener. There is no CORS layer, so
//! cross-origin reads are denied by the browser.

use crate::error::ApiError;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

/// Name of the header every state-changing request must carry (value `1`).
pub const REQUEST_HEADER: &str = "x-imgstow-request";
pub const SESSION_COOKIE: &str = "imgstow_session";

const MAX_SESSIONS: usize = 64;
const LOGIN_FAILURE_WINDOW: Duration = Duration::from_secs(60);
const MAX_LOGIN_FAILURES: usize = 10;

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

#[derive(Debug, Clone)]
pub struct SecurityConfig {
    pub access_key: AccessKey,
    /// Accepted `Host` header values, compared case-insensitively, e.g. `127.0.0.1:8787`.
    pub allowed_hosts: Vec<String>,
    /// Accepted `Origin` values on state-changing requests, e.g. `http://127.0.0.1:8787`.
    pub allowed_origins: Vec<String>,
    /// Adds `Secure` to the session cookie. Required behind TLS.
    pub secure_cookies: bool,
    /// Sessions expire after this much inactivity.
    pub session_idle_timeout: Duration,
}

impl SecurityConfig {
    /// Configuration for a listener bound to a loopback address. Accepts the
    /// literal address and `localhost` with the bound port.
    pub fn loopback(addr: SocketAddr, access_key: AccessKey) -> Self {
        let port = addr.port();
        let literal = match addr {
            SocketAddr::V4(v4) => v4.ip().to_string(),
            SocketAddr::V6(v6) => format!("[{}]", v6.ip()),
        };
        let hosts = vec![format!("{literal}:{port}"), format!("localhost:{port}")];
        let origins = hosts.iter().map(|h| format!("http://{h}")).collect();
        Self {
            access_key,
            allowed_hosts: hosts,
            allowed_origins: origins,
            secure_cookies: false,
            session_idle_timeout: Duration::from_secs(7 * 24 * 3600),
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
}

pub enum LoginError {
    InvalidKey,
    TooManyAttempts,
}

impl Sessions {
    pub fn new(config: SecurityConfig) -> Self {
        Self {
            config,
            app: None,
            active: Mutex::new(HashMap::new()),
            failures: Mutex::new(VecDeque::new()),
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
        if !self.config.access_key.verify(key) {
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
        let max_age = self.config.session_idle_timeout.as_secs();
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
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
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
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

    let is_api = request.uri().path().starts_with("/api/");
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

/// Inner guard for protected API routes.
pub async fn require_session(State(sessions): State<Arc<Sessions>>, request: Request, next: Next) -> Response {
    match session_token(request.headers()) {
        Some(token) if sessions.touch(&token) => next.run(request).await,
        _ => ApiError::unauthenticated().into_response(),
    }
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
