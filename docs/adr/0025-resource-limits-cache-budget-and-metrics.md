# 0025 Resource limits, thumbnail cache budget and metrics

- Status: Accepted
- Date: 2026-12-19
- Requirements: PERF-05, PERF-03, OPS-01

## Context

PERF-05 asks for a configurable cache size and worker limits, priority for visible media
and metrics for the cache hit ratio, median and p95 processing times, database queries
and the memory peak. So far the worker counts were derived from the CPU count only, the
thumbnail cache grew without bound, and a cached thumbnail waited for a free render slot
like a new one.

## Decision

- **Limits are host options** (server: `--scan-workers`, `--thumbnail-workers`,
  `--cache-size-mb`, also as `IMGSTOW_*` environment variables; the desktop host uses the
  defaults). Workers default to the CPU count clamped to 2–8 (scans and imports) and 1–4
  (thumbnails), at most 64. The cache budget defaults to 4096 MiB (about 100,000
  thumbnails); 0 means no limit.
- **Cached thumbnails never wait** for a render slot: the cache is checked before a slot
  is taken, so the grid shows what exists at once while new thumbnails are rendered in
  the slots (the visible ones first, as the grid requests only those).
- **Least recently used eviction**: a thumbnail served from the cache gets its
  modification time set to now, at most once an hour (one metadata write instead of one
  per request; access times are unreliable with `noatime`/`relatime`). At start and
  after every 200 new thumbnails a background check measures the thumbnails below
  `cache/<library>/thumbnails` and, above the budget, removes the oldest until they take
  at most 90 % of it. Only finished thumbnails (`*.jpg`, not hidden temporary files) are
  considered; at most one check runs at a time. A removed thumbnail is rendered again on
  demand; derivative records stay valid because the file's existence is checked first.
- **Metrics in memory**, since the start of the process, at `GET /system/metrics` and in
  the settings ("Performance"): the limits; cache size, budget and evictions; thumbnail
  hits, misses and hit ratio; render time per thumbnail and processing time per scanned
  file as median and p95 of the most recent 2048 measurements (nearest rank); catalog
  round trips, counted as connection checkouts (one per statement outside a
  transaction, one per transaction); the peak resident memory (`VmHWM` on Linux, not yet
  measured on macOS and Windows).

## Alternatives considered

- **A metrics crate with Prometheus export**: useful for servers with monitoring, but a
  new dependency and an open endpoint format for a local single-user app; the JSON
  report can be scraped later if needed.
- **Counting every SQL statement** through sqlx's query logging (tracing events): exact,
  but it formats a summary of each statement whenever a subscriber listens, which costs
  time on large scans. The checkout count is free and tracks the same load.
- **An LRU index in the catalog**: exact access order, but a database write per served
  thumbnail; file modification times are enough for a regenerable cache.
- **Access times (`atime`)**: not reliable on common mount options.

## Consequences

- The cache can briefly exceed its budget by up to 200 thumbnails between checks.
- Metrics reset with every start; they describe the running process, not history.
- macOS and Windows report no memory peak until a platform call is added (no new
  dependency in this step).
