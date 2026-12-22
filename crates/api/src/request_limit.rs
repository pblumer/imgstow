//! Requests per client address (ADR 0071). A server reachable from other
//! machines answers each client address from a bucket of requests that
//! refills at a steady rate; when it is empty the client gets `429` with
//! `Retry-After` until enough has refilled. This bounds what one address can
//! ask of the server; it does not stop a flood from many addresses, which
//! belongs to the network in front of it.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Most client addresses kept; past it, the ones that have been quiet
/// longest are forgotten first (they would have a full bucket anyway).
const MAX_CLIENTS: usize = 10_000;

/// How many requests one client address may make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestLimit {
    /// Steady rate the bucket refills at.
    pub per_minute: u32,
    /// Requests a client may make at once after a quiet while.
    pub burst: u32,
}

impl RequestLimit {
    /// The default of a server reachable from other machines: 50 requests a
    /// second on average and 1000 at once. A browser scrolling a large
    /// library asks for many thumbnails quickly; people sharing one address
    /// (a household behind a router) share the bucket.
    pub const DEFAULT: Self = Self::per_minute(3000);

    /// A rate per minute with a burst of a third of it (at least 1).
    #[must_use]
    pub const fn per_minute(per_minute: u32) -> Self {
        let burst = per_minute / 3;
        Self {
            per_minute,
            burst: if burst == 0 { 1 } else { burst },
        }
    }
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

/// The buckets of the client addresses seen recently.
pub(crate) struct RequestBuckets {
    limit: RequestLimit,
    buckets: Mutex<HashMap<IpAddr, Bucket>>,
}

impl RequestBuckets {
    pub(crate) fn new(limit: RequestLimit) -> Self {
        Self {
            limit,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    fn rate(&self) -> f64 {
        f64::from(self.limit.per_minute.max(1)) / 60.0
    }

    /// Takes one request from the client's bucket, or says how long until
    /// the next one is possible.
    pub(crate) fn take(&self, client: IpAddr) -> Result<(), Duration> {
        self.take_at(client, Instant::now())
    }

    fn take_at(&self, client: IpAddr, now: Instant) -> Result<(), Duration> {
        let key = client_key(client);
        let rate = self.rate();
        let burst = f64::from(self.limit.burst.max(1));
        let level = |b: &Bucket| (b.tokens + now.saturating_duration_since(b.at).as_secs_f64() * rate).min(burst);
        let mut buckets = self.buckets.lock().unwrap_or_else(|p| p.into_inner());
        if buckets.len() >= MAX_CLIENTS && !buckets.contains_key(&key) {
            buckets.retain(|_, b| level(b) < burst);
            if buckets.len() >= MAX_CLIENTS
                && let Some(quietest) = buckets.iter().min_by_key(|(_, b)| b.at).map(|(k, _)| *k)
            {
                buckets.remove(&quietest);
            }
        }
        let bucket = buckets.entry(key).or_insert(Bucket { tokens: burst, at: now });
        bucket.tokens = level(bucket);
        bucket.at = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((1.0 - bucket.tokens) / rate))
        }
    }

    #[cfg(test)]
    fn clients(&self) -> usize {
        self.buckets.lock().unwrap().len()
    }
}

/// One bucket per IPv4 address and per IPv6 /64 network: a single machine
/// usually gets a whole /64 and could otherwise pick a new address per
/// request.
fn client_key(client: IpAddr) -> IpAddr {
    match client.to_canonical() {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            let mut octets = v6.octets();
            octets[8..].fill(0);
            IpAddr::V6(octets.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn a_burst_then_the_steady_rate() {
        let buckets = RequestBuckets::new(RequestLimit::per_minute(60));
        assert_eq!(RequestLimit::per_minute(60).burst, 20);
        let start = Instant::now();
        for _ in 0..20 {
            assert!(buckets.take_at(ip("192.0.2.1"), start).is_ok());
        }
        let wait = buckets.take_at(ip("192.0.2.1"), start).unwrap_err();
        assert!(wait <= Duration::from_secs(1) && wait > Duration::ZERO, "{wait:?}");
        // Another address has its own bucket.
        assert!(buckets.take_at(ip("192.0.2.2"), start).is_ok());
        // One request a second refills.
        let later = start + Duration::from_secs(1);
        assert!(buckets.take_at(ip("192.0.2.1"), later).is_ok());
        assert!(buckets.take_at(ip("192.0.2.1"), later).is_err());
        // A quiet while fills the bucket again, but no further than the burst.
        let much_later = start + Duration::from_secs(3600);
        for _ in 0..20 {
            assert!(buckets.take_at(ip("192.0.2.1"), much_later).is_ok());
        }
        assert!(buckets.take_at(ip("192.0.2.1"), much_later).is_err());
    }

    #[test]
    fn an_ipv6_network_shares_one_bucket() {
        let buckets = RequestBuckets::new(RequestLimit::per_minute(3));
        let now = Instant::now();
        assert!(buckets.take_at(ip("2001:db8:1:2::1"), now).is_ok());
        assert!(buckets.take_at(ip("2001:db8:1:2:ffff::9"), now).is_err());
        assert!(buckets.take_at(ip("2001:db8:1:3::1"), now).is_ok());
        // An IPv4 address mapped into IPv6 counts as itself.
        assert!(buckets.take_at(ip("192.0.2.1"), now).is_ok());
        assert!(buckets.take_at(ip("::ffff:192.0.2.1"), now).is_err());
    }

    #[test]
    fn many_addresses_stay_bounded() {
        let buckets = RequestBuckets::new(RequestLimit::per_minute(3));
        let now = Instant::now();
        for i in 0..(MAX_CLIENTS as u32 + 50) {
            let client = IpAddr::V4(std::net::Ipv4Addr::from(0x0a00_0000 + i));
            assert!(buckets.take_at(client, now).is_ok());
        }
        assert!(buckets.clients() <= MAX_CLIENTS);
    }
}
