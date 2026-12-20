//! Which S3 endpoints may be reached (STO-02 SSRF protection, ADR 0047).
//!
//! The policy is checked twice: when a root is added (scheme, and the host if
//! it is an address) and on every connection, by a DNS resolver that drops
//! addresses the policy refuses. Checking at connection time also covers a
//! name that resolves to an allowed address first and to a refused one later
//! (DNS rebinding). The SDK does not follow redirects.

use aws_smithy_runtime_api::client::dns::{DnsFuture, ResolveDns, ResolveDnsError};
use imgstow_application::{AppError, AppResult};
use std::net::IpAddr;

/// What an installation lets S3 roots reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointPolicy {
    /// Loopback and private networks (a NAS or a local S3 server). Off for
    /// shared or cloud installations.
    pub allow_private: bool,
    /// Plain `http://` to hosts other than loopback.
    pub allow_http: bool,
}

impl Default for EndpointPolicy {
    /// A desktop or family server: private networks yes, plain HTTP only to
    /// this machine.
    fn default() -> Self {
        Self {
            allow_private: true,
            allow_http: false,
        }
    }
}

impl EndpointPolicy {
    /// Whether a connection to `ip` is allowed. Link-local addresses (cloud
    /// metadata services live there), unspecified, multicast and broadcast
    /// addresses are never allowed.
    pub fn allows_ip(&self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            v4 => v4,
        };
        match ip {
            IpAddr::V4(v4) => {
                let o = v4.octets();
                if v4.is_unspecified() || v4.is_link_local() || v4.is_multicast() || v4.is_broadcast() || o[0] == 0 {
                    return false;
                }
                let private = v4.is_loopback() || v4.is_private() || (o[0] == 100 && (64..128).contains(&o[1]));
                !private || self.allow_private
            }
            IpAddr::V6(v6) => {
                let s = v6.segments();
                let link_local = (s[0] & 0xffc0) == 0xfe80;
                if v6.is_unspecified() || v6.is_multicast() || link_local {
                    return false;
                }
                let private = v6.is_loopback() || (s[0] & 0xfe00) == 0xfc00;
                !private || self.allow_private
            }
        }
    }

    /// Checks a validated endpoint (`http(s)://host[:port]`) before any
    /// connection: the scheme, and the address when the host is one.
    pub fn check_endpoint(&self, endpoint: &str) -> AppResult<()> {
        let (https, rest) = match endpoint.strip_prefix("https://") {
            Some(rest) => (true, rest),
            None => (false, endpoint.strip_prefix("http://").unwrap_or(endpoint)),
        };
        let host = match rest.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or(""),
            None => rest.split(':').next().unwrap_or(""),
        };
        let address = host.parse::<IpAddr>().ok();
        let loopback = host == "localhost" || address.is_some_and(|ip| ip.is_loopback());
        if !https && !loopback && !self.allow_http {
            return Err(AppError::Forbidden(
                "plain http:// endpoints are only allowed on this machine; use https://".into(),
            ));
        }
        if loopback && !self.allow_private {
            return Err(AppError::Forbidden(
                "this installation does not reach local endpoints".into(),
            ));
        }
        if let Some(ip) = address
            && !self.allows_ip(ip)
        {
            return Err(AppError::Forbidden(format!(
                "the endpoint address {ip} is not allowed in this installation"
            )));
        }
        Ok(())
    }
}

/// A resolver that returns only the addresses the policy allows.
#[derive(Debug, Clone)]
pub(crate) struct GuardedResolver {
    pub(crate) policy: EndpointPolicy,
}

impl ResolveDns for GuardedResolver {
    fn resolve_dns<'a>(&'a self, name: &'a str) -> DnsFuture<'a> {
        DnsFuture::new(async move {
            let found: Vec<IpAddr> = tokio::net::lookup_host((name, 0))
                .await
                .map_err(ResolveDnsError::new)?
                .map(|a| a.ip())
                .collect();
            let allowed: Vec<IpAddr> = found.iter().copied().filter(|ip| self.policy.allows_ip(*ip)).collect();
            if allowed.is_empty() {
                return Err(ResolveDnsError::new(format!(
                    "{name} resolves only to addresses this installation does not reach"
                )));
            }
            Ok(allowed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn metadata_and_link_local_addresses_are_never_reached() {
        for policy in [
            EndpointPolicy::default(),
            EndpointPolicy {
                allow_private: true,
                allow_http: true,
            },
        ] {
            for bad in [
                "169.254.169.254",
                "0.0.0.0",
                "224.0.0.1",
                "255.255.255.255",
                "fe80::1",
                "::",
                "::ffff:169.254.169.254",
                "0.1.2.3",
            ] {
                assert!(!policy.allows_ip(ip(bad)), "{bad}");
            }
            assert!(policy.allows_ip(ip("52.95.110.1")));
        }
    }

    #[test]
    fn private_networks_follow_the_policy() {
        let open = EndpointPolicy::default();
        let closed = EndpointPolicy {
            allow_private: false,
            allow_http: false,
        };
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.20",
            "172.16.0.1",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(open.allows_ip(ip(private)), "{private}");
            assert!(!closed.allows_ip(ip(private)), "{private}");
        }
    }

    #[test]
    fn plain_http_is_for_this_machine_only() {
        let p = EndpointPolicy::default();
        assert!(p.check_endpoint("http://127.0.0.1:9000").is_ok());
        assert!(p.check_endpoint("http://localhost:9000").is_ok());
        assert!(p.check_endpoint("http://[::1]:9000").is_ok());
        assert!(p.check_endpoint("http://nas.local:9000").is_err());
        assert!(p.check_endpoint("https://nas.local:9000").is_ok());
        assert!(p.check_endpoint("https://169.254.169.254").is_err());
        let lan_http = EndpointPolicy { allow_http: true, ..p };
        assert!(lan_http.check_endpoint("http://192.168.1.5:9000").is_ok());
        let cloud = EndpointPolicy {
            allow_private: false,
            allow_http: false,
        };
        assert!(cloud.check_endpoint("http://127.0.0.1:9000").is_err());
        assert!(cloud.check_endpoint("https://10.0.0.1").is_err());
    }
}
