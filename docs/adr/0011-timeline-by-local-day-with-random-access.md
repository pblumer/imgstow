# 0011 Timeline by local capture day, day counts and random access

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-02.1, LIB-02.4, PERF-01, PERF-03, PERF-04

## Context

M1 needs a timeline grouped by year, month and day, sorting, filters, and a
scrollable grid for 100'000 media, plus a scaling test with 1'000'000 catalog records.
Until now the timeline was ordered by `capture_sort` (the UTC instant if the offset is
known) and read with keyset pages only. Two consequences:

- A day group by local date is not contiguous in UTC order: a photo taken at 00:30
  in Tokyo sorts before an evening photo in Zurich of the previous local day.
- Reaching the end of a 100k timeline meant hundreds of sequential page requests,
  each also counting the whole selection.

## Decision

- The timeline is ordered by the **local wall-clock capture time** (`capture_local`,
  then id), newest or oldest first. This is the time photographers think in and makes
  every capture day exactly one contiguous run. `capture_sort` stays stored for later
  uses (e.g. an "exact instant" sort).
- `GET /api/v1/libraries/{id}/timeline` returns the days with media and their counts,
  in timeline order and with the same filters as the asset list (folder, kind, order).
  The client derives year/month/day sections, the scroll height and positions.
- `GET /assets` accepts `day=YYYY-MM-DD&offset=n`: it starts at the first item of that
  day (in the requested order) and skips `n`. With the day counts, any position of the
  timeline is one query away. Keyset cursors (now carrying the order) still serve
  sequential reading. `total` is only computed for the first page.
- Day counts of whole libraries are kept in `asset_day_counts` (library, day, kind),
  maintained by triggers on `assets` (insert, delete, update of library, capture day
  or kind) and backfilled by migration 0003. Timeline summaries and totals without a
  folder filter read a few thousand rows instead of every asset. Folder-filtered
  timelines are counted live.
- The timeline index is `(library_id, capture_local DESC, id DESC, kind)`; cursor
  conditions use row values `(capture_local, id) < (?, ?)` so SQLite seeks in it.
  Recursive folder filters use the range `parent_path >= 'p/' AND < 'p0'` instead of
  `LIKE`, so the folder index applies (replaces the LIKE of ADR 0010).
- The UI keeps loaded pages (200 items, aligned) in a map around the visible range,
  loads missing pages directly by day + offset, and lays out sections with headers in
  the virtualized grid. Group level and order are view settings; the kind filter is
  per session.

## Alternatives considered

- Keep UTC order and group by consecutive runs: groups would split and repeat around
  midnight for travellers; counts per group could not be computed in advance.
- `OFFSET n` on the whole timeline: cost grows with the position (a full index walk to
  the end of a large library); day + offset bounds the skipped rows by one day.
- Counting on every request: 0.5 s per summary at 1M records (measured).

## Consequences

- Sort order changes for media with known, differing offsets (rare within a library;
  visible only across time zones). The capture time shown is unchanged.
- The triggers make inserts of assets slightly more expensive (one upsert per row).
- Positions can shift while a scan adds media; the UI reloads the summary and the
  visible pages together (on job events) so it never mixes two states.
- Browser layout limits: the grid's canvas height grows with the item count (about
  7.6 million px for 100k items at the default size). Browsers cap element heights at
  roughly 17–33 million px, which a library of a few hundred thousand media at large
  thumbnail sizes can exceed. Scaled scrolling for such libraries is open work.
