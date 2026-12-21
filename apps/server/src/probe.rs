//! Checks an imgstow server before the desktop opens it (API-04, DEP-03,
//! ADR 0059): is the address valid, does a server answer, is it imgstow, and
//! does it offer the API this app was built for. The window then shows the
//! server's own web UI, so the check needs only the public health address.

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use rustls::pki_types::CertificateDer;
use serde::Deserialize;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// How long a server may take to answer.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Health answers are a few hundred bytes.
const MAX_BODY: usize = 64 * 1024;

/// The address of a server: `https://host[:port]`, or `http://` for this
/// machine only (loopback), without path, query or user name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress {
    origin: String,
}

impl ServerAddress {
    pub fn parse(value: &str) -> Result<Self, String> {
        let value = value.trim();
        let (scheme, rest) = value
            .split_once("://")
            .ok_or_else(|| format!("{value}: give the address with https://"))?;
        let scheme = scheme.to_ascii_lowercase();
        let authority = rest.strip_suffix('/').unwrap_or(rest).to_ascii_lowercase();
        let valid = !authority.is_empty()
            && authority
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
        if !valid {
            return Err(format!(
                "{value}: the address is a host name with an optional port, without a path"
            ));
        }
        let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
            // IPv6 literal: [addr] or [addr]:port
            let (addr, after) = rest
                .split_once(']')
                .ok_or_else(|| format!("{value}: unclosed [ in the address"))?;
            (
                format!("[{addr}]"),
                after
                    .strip_prefix(':')
                    .map(str::to_owned)
                    .or_else(|| (!after.is_empty()).then(String::new)),
            )
        } else {
            match authority.split_once(':') {
                Some((host, port)) => (host.to_owned(), Some(port.to_owned())),
                None => (authority.clone(), None),
            }
        };
        if host.is_empty() || port.is_some_and(|p| p.parse::<u16>().is_err()) {
            return Err(format!("{value}: give a host name and, if needed, a port number"));
        }
        let host = host.as_str();
        let loopback = matches!(host, "localhost" | "[::1]") || host.starts_with("127.");
        match scheme.as_str() {
            "https" => {}
            "http" if loopback => {}
            "http" => {
                return Err(format!(
                    "{value}: other machines are reached over https:// only, so that passwords and photos are encrypted"
                ));
            }
            _ => return Err(format!("{value}: give the address with https://")),
        }
        Ok(Self {
            origin: format!("{scheme}://{authority}"),
        })
    }

    /// `https://host[:port]`, the origin of the server's web UI.
    pub fn origin(&self) -> &str {
        &self.origin
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.origin)
    }
}

/// What a compatible server says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServerInfo {
    pub version: String,
    pub api_versions: Vec<String>,
    pub api_revision: u32,
}

/// Why a server cannot be opened. The messages are for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// No answer: wrong address, server stopped, no network.
    Unreachable(String),
    /// The certificate is not trusted by this machine, or names another host.
    Certificate(String),
    /// Something answers, but not an imgstow server.
    NotImgstow,
    /// An imgstow server without the API major version of this app.
    Incompatible { server: String, offered: Vec<String> },
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(detail) => write!(f, "the server does not answer ({detail})"),
            Self::Certificate(detail) => write!(
                f,
                "the server's certificate is not trusted by this computer ({detail}); use a certificate from a known authority, such as Let's Encrypt"
            ),
            Self::NotImgstow => f.write_str("the address answers, but not as an imgstow server"),
            Self::Incompatible { server, offered } => write!(
                f,
                "the server (imgstow {server}) offers API {} and this app needs API {}: update the older of the two",
                offered.join(", "),
                imgstow_api::routes::API_VERSION
            ),
        }
    }
}

impl std::error::Error for ProbeError {}

/// Asks the server at `address` for its health. `extra_roots` are trusted
/// besides the system's certificate authorities (tests).
pub async fn probe(address: &ServerAddress, extra_roots: &[CertificateDer<'static>]) -> Result<ServerInfo, ProbeError> {
    let mut roots = rustls::RootCertStore::empty();
    // Certificates the system store cannot parse are skipped.
    let native = rustls_native_certs::load_native_certs();
    roots.add_parsable_certificates(native.certs);
    roots.add_parsable_certificates(extra_roots.iter().cloned());
    // ring, as for the S3 client and the server's own TLS (ADR 0058).
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| ProbeError::Unreachable(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .build();
    let client: Client<_, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build(connector);

    let uri: axum::http::Uri = format!("{}/api/v1/health", address.origin())
        .parse()
        .map_err(|_| ProbeError::Unreachable("invalid address".into()))?;
    let response = tokio::time::timeout(TIMEOUT, client.get(uri))
        .await
        .map_err(|_| ProbeError::Unreachable("no answer within 10 seconds".into()))?
        .map_err(classify)?;
    if !response.status().is_success() {
        return Err(ProbeError::NotImgstow);
    }
    let body = tokio::time::timeout(TIMEOUT, Limited::new(response.into_body(), MAX_BODY).collect())
        .await
        .map_err(|_| ProbeError::Unreachable("the answer did not end".into()))?
        .map_err(|_| ProbeError::NotImgstow)?
        .to_bytes();
    let info: ServerInfo = serde_json::from_slice(&body).map_err(|_| ProbeError::NotImgstow)?;
    if !info.api_versions.iter().any(|v| v == imgstow_api::routes::API_VERSION) {
        return Err(ProbeError::Incompatible {
            server: info.version,
            offered: info.api_versions,
        });
    }
    Ok(info)
}

/// Tells certificate problems apart from other connection failures.
fn classify(err: hyper_util::client::legacy::Error) -> ProbeError {
    let mut detail = err.to_string();
    let mut source = std::error::Error::source(&err);
    let mut certificate = false;
    while let Some(cause) = source {
        let text = cause.to_string();
        if text.contains("certificate") || text.contains("UnknownIssuer") || text.contains("NotValidForName") {
            certificate = true;
        }
        detail = text;
        source = cause.source();
    }
    if certificate {
        ProbeError::Certificate(detail)
    } else {
        ProbeError::Unreachable(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_https_or_this_machine() {
        let ok = |v: &str| ServerAddress::parse(v).map(|a| a.origin().to_owned());
        assert_eq!(ok("https://Photos.Example/").unwrap(), "https://photos.example");
        assert_eq!(
            ok(" https://photos.example:8443 ").unwrap(),
            "https://photos.example:8443"
        );
        assert_eq!(ok("http://127.0.0.1:8787").unwrap(), "http://127.0.0.1:8787");
        assert_eq!(ok("http://localhost:8787").unwrap(), "http://localhost:8787");
        assert_eq!(ok("http://[::1]:8787").unwrap(), "http://[::1]:8787");
        assert_eq!(ok("https://[2001:db8::1]:8443").unwrap(), "https://[2001:db8::1]:8443");
        for bad in [
            "photos.example",
            "http://photos.example",
            "http://192.168.1.5:8787",
            "ftp://photos.example",
            "https://photos.example/app",
            "https://user@photos.example",
            "https://photos.example:port",
            "https://",
        ] {
            assert!(ServerAddress::parse(bad).is_err(), "{bad}");
        }
    }
}
