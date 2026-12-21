//! Quotas of a tenant's provided storage (ADR 0066): the bytes stored below
//! the tenant's prefix and the requests per day (UTC) to the provided
//! storage. The tenant's own buckets are not counted: their cost is the
//! tenant's.
//!
//! Bytes are measured at the provider (a listing of the prefix) when the
//! tenant opens and every hour; between measurements, uploads are added.
//! Deletes are only seen by the next measurement, so the count errs on the
//! high side and refuses early rather than late.

use imgstow_application::s3::S3Connection;
use imgstow_application::{AppError, AppResult};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Limits set by the operator; `None`: unlimited.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuotaLimits {
    pub storage_bytes: Option<u64>,
    pub requests_per_day: Option<u64>,
}

/// What a tenant used, as the API shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaUsage {
    pub limits: QuotaLimits,
    /// `None` until the first measurement.
    pub stored_bytes: Option<u64>,
    pub requests_today: u64,
}

/// The quota of one tenant's provided storage.
#[derive(Debug)]
pub struct Quota {
    endpoint: Option<String>,
    bucket: String,
    /// The tenant's prefix, ending in `/`.
    prefix: String,
    limits: Mutex<QuotaLimits>,
    stored: AtomicU64,
    measured: AtomicBool,
    /// (day number since the epoch, requests that day)
    day: Mutex<(i64, u64)>,
}

fn today() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp().div_euclid(86_400)
}

impl Quota {
    /// The quota of the provided storage at `endpoint`/`bucket`/`prefix`.
    pub fn new(endpoint: Option<String>, bucket: String, prefix: &str, limits: QuotaLimits) -> Self {
        let trimmed = prefix.trim().trim_matches('/');
        Self {
            endpoint,
            bucket,
            prefix: format!("{trimmed}/"),
            limits: Mutex::new(limits),
            stored: AtomicU64::new(0),
            measured: AtomicBool::new(false),
            day: Mutex::new((today(), 0)),
        }
    }

    pub fn set_limits(&self, limits: QuotaLimits) {
        *self.limits.lock().unwrap_or_else(|e| e.into_inner()) = limits;
    }

    pub fn limits(&self) -> QuotaLimits {
        *self.limits.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The prefix and bucket the measurement lists.
    pub(crate) fn scope(&self) -> (&str, &str) {
        (&self.bucket, &self.prefix)
    }

    /// Whether a root's connection lies in the provided storage.
    pub(crate) fn covers(&self, connection: &S3Connection) -> bool {
        connection.endpoint == self.endpoint
            && connection.bucket == self.bucket
            && connection.prefix.starts_with(&self.prefix)
    }

    /// Counts a request; refuses it once the day's requests are used up.
    pub(crate) fn request(&self) -> AppResult<()> {
        let limit = self.limits().requests_per_day;
        let mut day = self.day.lock().unwrap_or_else(|e| e.into_inner());
        let now = today();
        if day.0 != now {
            *day = (now, 0);
        }
        if limit.is_some_and(|max| day.1 >= max) {
            return Err(AppError::QuotaExceeded(
                "the requests of today to the provided storage are used up; try again tomorrow (UTC) or ask the operator"
                    .into(),
            ));
        }
        day.1 += 1;
        Ok(())
    }

    /// Checks that `bytes` more fit; refuses when they would exceed the limit.
    pub(crate) fn reserve(&self, bytes: u64) -> AppResult<()> {
        if let Some(max) = self.limits().storage_bytes
            && self.measured.load(Ordering::SeqCst)
            && self.stored.load(Ordering::SeqCst).saturating_add(bytes) > max
        {
            return Err(AppError::QuotaExceeded(format!(
                "the provided storage is full ({} MB of {} MB used); delete media or ask the operator for more",
                self.stored.load(Ordering::SeqCst) / 1_000_000,
                max / 1_000_000
            )));
        }
        Ok(())
    }

    /// Adds an upload that succeeded.
    pub(crate) fn stored(&self, bytes: u64) {
        self.stored.fetch_add(bytes, Ordering::SeqCst);
    }

    /// Sets the bytes measured at the provider.
    pub(crate) fn measured(&self, bytes: u64) {
        self.stored.store(bytes, Ordering::SeqCst);
        self.measured.store(true, Ordering::SeqCst);
    }

    pub fn usage(&self) -> QuotaUsage {
        let day = *self.day.lock().unwrap_or_else(|e| e.into_inner());
        QuotaUsage {
            limits: self.limits(),
            stored_bytes: self
                .measured
                .load(Ordering::SeqCst)
                .then(|| self.stored.load(Ordering::SeqCst)),
            requests_today: if day.0 == today() { day.1 } else { 0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(prefix: &str) -> S3Connection {
        S3Connection {
            endpoint: Some("http://127.0.0.1:9000".into()),
            region: "us-east-1".into(),
            bucket: "provided".into(),
            prefix: prefix.into(),
            path_style: true,
            credential_id: "x".into(),
        }
    }

    #[test]
    fn limits_count_requests_and_bytes() {
        let quota = Quota::new(
            Some("http://127.0.0.1:9000".into()),
            "provided".into(),
            "tenants/anna",
            QuotaLimits {
                storage_bytes: Some(1000),
                requests_per_day: Some(2),
            },
        );
        assert!(quota.covers(&connection("tenants/anna/lib/")));
        assert!(!quota.covers(&connection("tenants/annabel/lib/")));
        assert!(quota.request().is_ok());
        assert!(quota.request().is_ok());
        assert!(matches!(quota.request(), Err(AppError::QuotaExceeded(_))));
        assert_eq!(quota.usage().requests_today, 2);
        // Not measured yet: nothing is refused for bytes.
        assert!(quota.reserve(5000).is_ok());
        quota.measured(900);
        assert!(quota.reserve(100).is_ok());
        assert!(matches!(quota.reserve(101), Err(AppError::QuotaExceeded(_))));
        quota.stored(100);
        assert!(quota.reserve(1).is_err());
        quota.set_limits(QuotaLimits::default());
        assert!(quota.reserve(u64::MAX).is_ok());
        assert!(quota.request().is_ok());
        assert_eq!(quota.usage().stored_bytes, Some(1000));
    }
}
