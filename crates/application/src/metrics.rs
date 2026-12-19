//! Runtime metrics of one process (PERF-05, ADR 0025): thumbnail cache hits,
//! processing times, catalog round trips and the memory peak. Kept in memory;
//! they start at zero with every start of the application.

use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use utoipa::ToSchema;

/// Durations kept per kind for the median and p95 (the most recent ones).
const SAMPLES: usize = 2048;

/// Recent durations in microseconds, as a ring.
#[derive(Debug, Default)]
pub(crate) struct Samples {
    ring: Vec<u64>,
    next: usize,
    total: u64,
}

impl Samples {
    pub(crate) fn record(&mut self, duration: Duration) {
        let micros = u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
        if self.ring.len() < SAMPLES {
            self.ring.push(micros);
        } else {
            self.ring[self.next] = micros;
        }
        self.next = (self.next + 1) % SAMPLES;
        self.total += 1;
    }

    fn summary(&self) -> Timing {
        let mut sorted = self.ring.clone();
        sorted.sort_unstable();
        Timing {
            count: self.total,
            median_ms: percentile(&sorted, 50),
            p95_ms: percentile(&sorted, 95),
        }
    }
}

/// Nearest-rank percentile of sorted microseconds, in milliseconds.
fn percentile(sorted: &[u64], p: usize) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    // Precision loss is irrelevant for durations far below 2^52 µs.
    #[allow(clippy::cast_precision_loss)]
    Some(sorted[rank - 1] as f64 / 1000.0)
}

#[derive(Debug, Default)]
pub(crate) struct Metrics {
    pub(crate) thumbnail_hits: AtomicU64,
    pub(crate) thumbnail_misses: AtomicU64,
    pub(crate) thumbnail_render: Mutex<Samples>,
    pub(crate) scan_file: Mutex<Samples>,
    pub(crate) cache_evicted_files: AtomicU64,
    pub(crate) cache_evicted_bytes: AtomicU64,
    /// Size of the thumbnail cache at its last check.
    pub(crate) cache_bytes: AtomicU64,
}

impl Metrics {
    pub(crate) fn time(samples: &Mutex<Samples>, duration: Duration) {
        if let Ok(mut s) = samples.lock() {
            s.record(duration);
        }
    }

    fn timing(samples: &Mutex<Samples>) -> Timing {
        samples.lock().map(|s| s.summary()).unwrap_or_default()
    }

    pub(crate) fn report(&self, limits: Limits, db_round_trips: u64) -> MetricsReport {
        let hits = self.thumbnail_hits.load(Ordering::Relaxed);
        let misses = self.thumbnail_misses.load(Ordering::Relaxed);
        #[allow(clippy::cast_precision_loss)]
        let hit_ratio = (hits + misses > 0).then(|| hits as f64 / (hits + misses) as f64);
        MetricsReport {
            limits,
            thumbnails: ThumbnailMetrics {
                hits,
                misses,
                hit_ratio,
                render: Self::timing(&self.thumbnail_render),
            },
            scan_files: Self::timing(&self.scan_file),
            cache: CacheMetrics {
                bytes: self.cache_bytes.load(Ordering::Relaxed),
                budget_bytes: limits.cache_budget_bytes,
                evicted_files: self.cache_evicted_files.load(Ordering::Relaxed),
                evicted_bytes: self.cache_evicted_bytes.load(Ordering::Relaxed),
            },
            db_round_trips,
            memory_peak_bytes: memory_peak_bytes(),
        }
    }
}

/// Configured limits, as reported with the metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Limits {
    /// Files a scan or import processes at the same time.
    pub scan_workers: usize,
    /// Thumbnails rendered at the same time.
    pub thumbnail_workers: usize,
    /// Size the thumbnail cache is kept below (0: no limit).
    pub cache_budget_bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, ToSchema)]
pub struct Timing {
    /// Measurements since the start.
    pub count: u64,
    /// Median of the recent measurements, in milliseconds.
    pub median_ms: Option<f64>,
    /// 95th percentile of the recent measurements, in milliseconds.
    pub p95_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, ToSchema)]
pub struct ThumbnailMetrics {
    /// Thumbnails served from the cache.
    pub hits: u64,
    /// Thumbnails that had to be rendered (or could not be).
    pub misses: u64,
    pub hit_ratio: Option<f64>,
    /// Render time per thumbnail.
    pub render: Timing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct CacheMetrics {
    /// Size of the thumbnail cache at its last check.
    pub bytes: u64,
    pub budget_bytes: u64,
    /// Thumbnails removed to stay within the budget since the start.
    pub evicted_files: u64,
    pub evicted_bytes: u64,
}

/// Runtime metrics since the start of the application.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct MetricsReport {
    pub limits: Limits,
    pub thumbnails: ThumbnailMetrics,
    /// Processing time per file in scans (stat check, hash and metadata as needed).
    pub scan_files: Timing,
    pub cache: CacheMetrics,
    /// Catalog database round trips: statements outside a transaction and
    /// transactions, each counted once.
    pub db_round_trips: u64,
    /// Peak resident memory of the process, where the platform reports it.
    pub memory_peak_bytes: Option<u64>,
}

/// Peak resident set size: `VmHWM` on Linux; not measured elsewhere yet.
fn memory_peak_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib * 1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_the_recent_samples() {
        let mut s = Samples::default();
        assert_eq!(s.summary(), Timing::default());
        for ms in 1..=100 {
            s.record(Duration::from_millis(ms));
        }
        let t = s.summary();
        assert_eq!((t.count, t.median_ms, t.p95_ms), (100, Some(50.0), Some(95.0)));
        // The ring keeps only the most recent samples.
        for _ in 0..SAMPLES {
            s.record(Duration::from_millis(7));
        }
        let t = s.summary();
        assert_eq!(
            (t.count, t.median_ms, t.p95_ms),
            (100 + SAMPLES as u64, Some(7.0), Some(7.0))
        );
    }

    #[test]
    fn hit_ratio_and_memory() {
        let m = Metrics::default();
        let limits = Limits {
            scan_workers: 4,
            thumbnail_workers: 2,
            cache_budget_bytes: 0,
        };
        assert_eq!(m.report(limits, 0).thumbnails.hit_ratio, None);
        m.thumbnail_hits.store(3, Ordering::Relaxed);
        m.thumbnail_misses.store(1, Ordering::Relaxed);
        let report = m.report(limits, 9);
        assert_eq!(report.thumbnails.hit_ratio, Some(0.75));
        assert_eq!(report.db_round_trips, 9);
        #[cfg(target_os = "linux")]
        assert!(report.memory_peak_bytes.unwrap() > 0);
    }
}
