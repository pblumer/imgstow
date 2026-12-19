# 0024 Scan pause and resume, and filter rules per folder

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-01.4, PERF-05, SAFE-01

## Context

LIB-01.4 asks for incremental scans with checkpoints, filters and pause/resume. A scan
(ADR 0004) walks a referenced folder, catalogs new and changed files and finally marks
the files it did not see as missing. Until now a scan could only be cancelled; a
cancelled or interrupted scan of a large folder started over, which re-reads every file's
size and time but re-hashes nothing (the stat check is cheap), so the cost of starting
over is mostly the walk and the catalog lookups. Folders often contain things the user
does not want in the catalog: exports, thumbnails of other programs, private subfolders.

## Decision

- **Pause** (`POST /jobs/{id}/pause`) stops a running scan: the walk stops, the files
  in progress (at most the scan's worker count) are finished and counted, and the job
  ends with the new status `paused`. Everything cataloged so far is kept; nothing is
  marked missing (the walk was incomplete). A cancel aborts the files in progress
  instead, but still counts those that were already finished.
- **Resume** (`POST /jobs/{id}/resume`) continues a `paused` or `interrupted` scan **as
  the same job**. The checkpoints are the existing per-file marks
  `asset_locations.last_seen_job`: a file already marked by this job with unchanged size,
  time, metadata version and sidecar is skipped without a catalog write and is not
  counted again. The counts `added`, `updated`, `unchanged`, `error_count` and
  `warning_count` continue; `discovered` and `processed` count the resumed walk. Only
  the newest scan of a folder can be resumed: a new scan of the folder ends a paused one
  as `cancelled` ("replaced by a new scan"), and resuming an older job is refused (409).
  When the resumed walk completes, unseen files are marked missing as usual: files seen
  before the pause carry the same job id, so they count as seen.
- **Filter rules per folder** (`PUT /folders/{id}/scan-filter`, stored as JSON in
  `storage_roots.scan_filter`): include and exclude globs over the path relative to the
  folder, `/` as separator. `*` and `?` stay within a name, `**` crosses folders, a
  leading `**/` may match no folder, ASCII case is ignored, a pattern without `/`
  applies to names at any depth. A file is cataloged when no exclude matches and, if
  includes exist, one of them does. A folder an exclude matches as a whole (`Private`,
  `Private/**`) is not even read. At most 100 patterns of 500 characters per list; `..`,
  `\` and control characters are refused. The matcher is a small memoized recursion in
  the domain crate (pattern × path bounded), no new dependency.
- **Left out is not missing**: cataloged files that the rules now leave out are kept as
  they are; reconciliation marks only files missing that the rules still accept. Removing
  them from the catalog stays an explicit action (trash). Clearing the rules brings new
  files in on the next scan.
- The web client offers pause and resume in the status bar and a "Scan rules" dialog per
  folder (one pattern per line), with "Save and scan".

## Alternatives considered

- **A separate checkpoint table or a walk cursor** (last path reached): the walk is
  sorted by name, but files can be added or renamed while paused, and the per-file
  marks already exist and are exact. A cursor would also miss files that appeared
  before it.
- **A new job per resume**: simpler status handling, but the per-file marks belong to one
  job id; a new job would have to accept two ids as "seen" when reconciling.
- **The `globset` crate**: well tested, but a new dependency (license review, size) for
  a handful of rules; the needed subset is small and fully tested here.
- **Removing left-out media from the catalog**: surprising and destructive; ratings,
  tags and album memberships would be lost by editing a pattern.

## Consequences

- Job status gains `paused`; migration 0015 rebuilds `jobs` and `job_issues` for the
  CHECK constraint (as 0010 did) and adds `storage_roots.scan_filter`.
- A paused scan holds no lock: the folder can be scanned anew, which replaces it.
- Interrupted scans (process ended) are resumable the same way, which makes restarts
  after a crash cheap for large folders.
- Watching folders for changes and configurable limits and metrics (PERF-05) are
  separate increments.
