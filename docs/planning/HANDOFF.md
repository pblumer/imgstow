# Handoff — work in progress (M0)

Status: 2026-12-17 (M0 complete on Linux: step 8 docs + CI done, local session). Branch `claude/tender-edison-v2xcwc`. Source of requirements:
`docs/prompts/imgstow-implementation.md` (unchanged). Scope being executed: section 15
(foundation docs + M0 vertical slice).

## Done and compiling

- `rust-toolchain.toml` (1.100.1, raised from 1.97.0 on 2026-12-17 to match the local Arch toolchain; CI uses the pin via rustup), Cargo workspace (`Cargo.toml`).
- `crates/domain`: UUIDv7 IDs, `MediaFormat`/`MediaKind` (extension classification),
  `RelativeMediaPath` (traversal/absolute/NUL rejection, NFC+lowercase collision key,
  Windows reserved names), `CaptureTime` with provenance (EXIF original/digitized,
  container, file mtime, cataloged), status enums. 9 unit tests pass.
- `crates/application`: ports (`CatalogRepository`, `StorageProvider`, `MetadataReader`,
  `ThumbnailRenderer`), `App` service (libraries, referenced read-only folders with
  `FolderPolicy` AnyLocalFolder/AllowList, overlap check, scan jobs, cancel, assets),
  `scan.rs` (incremental idempotent scan, missing-marking only after complete walk of a
  still-reachable root, never deletes), `thumbnails.rs` (cache keyed by
  library/sha256/edge, atomic temp+rename, failed-derivative memo per generator).

- `crates/catalog` (step 1, done): SQLite adapter for `CatalogRepository`, sqlx 0.9 runtime
  queries, schema in `migrations/sqlite/0001_init.sql` (STRICT tables, CHECK constraints,
  timeline index). WAL, foreign keys, busy timeout, `trusted_schema=OFF`. Refuses a data
  directory on a network FS (Linux, `/proc/self/mountinfo`; other OSes: no check yet).
  `backup_to` (VACUUM INTO), `integrity_check`. 7 unit + 8 integration tests pass.
- `crates/storage` (step 2, done): `FilesystemStorage`. Canonical confinement for every
  file access (symlink/`..` escape -> Forbidden), a registered root that now resolves
  elsewhere -> Unavailable, walk without following links, hidden entries and NAS/OS system
  folders skipped, streaming SHA-256, cancellation, capabilities read-only in M0.
  Known limit: TOCTOU between check and open by external tools (documented in the crate).
- Application contract changes in step 2: new `ScanEvent::Skipped` (warning, walk stays
  complete; used for non-UTF-8 names) and an empty walk never marks locations missing
  (unmounted mount points look empty).
- `tests/integration` (crate `imgstow-integration-tests`): end-to-end scan tests with real
  catalog + file system (idempotent rescan, originals byte/mtime unchanged, delete/change/
  return, empty walk, unreachable folder, non-UTF-8 name). Workspace: 40 tests pass.
- `crates/metadata` (step 3, done): `MediaMetadataReader`. EXIF in process via kamadak-exif
  (original -> digitized fallback, offsets kept unknown when absent, placeholder dates and
  0/0 GPS dropped as warnings), dimensions/orientation via `vipsheader -a` (libvips decides
  whether orientation is still to be applied: HEIF/AVIF report none because libheif
  applies irot/imir), video via `ffprobe` JSON (display matrix -> EXIF orientation, Apple
  local creation date preferred over UTC `creation_time`, ISO 6709 GPS, zero dates and
  0x0 streams rejected). `process` module: subprocess runner (argument list, null stdin,
  timeout, kill-on-drop, bounded and drained output) reused by step 4. File names with a
  `[` get a neutral symlink because libvips parses `name[options]`.
- `tests/fixtures/generate.py` + `tests/fixtures/media/` (all synthetic, < 13 KB each).
  Tool-dependent tests skip with a notice unless `IMGSTOW_REQUIRE_MEDIA_TOOLS=1` (CI).
- `crates/media` (step 4, done): `MediaRenderer` (ThumbnailRenderer). Photos and RAW via
  `vipsthumbnail --size NxN>` (shrink only, orientation applied once, `strip`), video via
  `ffmpeg -i file:<abs>` with `thumbnail` + `scale` filters (display rotation applied).
  Generator string contains the tool versions, so failed derivatives are retried after
  an upgrade. Verified on fixtures: orientation-6 JPEG (pixel check), AVIF, PNG (no
  upscaling), bracket names, rotated MP4, broken content -> Unsupported.
  RAW: decoded through libvips' LibRaw `dcrawload`; NOT verified (no RAW sample).
- Error contract: a missing tool or a timeout is `AppError::Unavailable` (never remembered
  as a failed derivative); a failing tool run is `Unsupported` (remembered per generator).
  `Unavailable` now displays as "unavailable: ..." instead of "storage unavailable: ...".
- `tests/integration/tests/media_slice.rs`: the M0 media slice with all real adapters
  (folder -> metadata -> catalog timeline -> thumbnails; media folder stays untouched).
  Workspace: 64 tests pass with `IMGSTOW_REQUIRE_MEDIA_TOOLS=1`.
- `crates/api` (step 5, done): axum 0.8 router, `/api/v1` (health, session, system,
  libraries, folders, scans, jobs, assets, thumbnail), one JSON error format
  (`{"error":{"code","message"}}`; `Unavailable` -> 503, `Unsupported` -> 422, internal
  details only logged). Security: access key (256 bit, constant-time check, 10 failures
  per minute -> 429) -> in-memory session cookie (`HttpOnly`, `SameSite=Strict`, idle
  timeout 7 days, `Secure` configurable), Host allow-list on every request (421),
  `X-Imgstow-Request: 1` + Origin allow-list on state-changing API calls, no CORS layer,
  CSP/nosniff/no-referrer/frame-deny/CORP same-origin, `no-store` on API responses,
  64 KiB JSON limit. Thumbnails with ETag (content hash) and 304. SPA embedded via
  rust-embed from `apps/web/dist` (`allow_missing`; a notice page when not built).
  OpenAPI 3.1 via utoipa 6, committed at `docs/api/openapi.json`; drift test
  (`IMGSTOW_UPDATE_OPENAPI=1 cargo test -p imgstow-api --test openapi` to regenerate).
  11 API tests incl. the slice over HTTP. Workspace: 75 tests pass.
  Note: cookies are not port-isolated, so another local site on 127.0.0.1 is same-site;
  the custom header (preflight never answered), Origin check and CORP cover this
  (threat model to record).
- `apps/server` (step 6a, done): crate `imgstow-server` = library with the host wiring
  shared with the desktop app (`build_app`, `start` -> `RunningHost` with `login_url`,
  graceful shutdown) + binary `imgstow-server` (clap: `--data-dir`, `--bind`
  [default 127.0.0.1:8787, loopback only, others refused], `--media-root` (repeatable,
  required -> `FolderPolicy::AllowList`), `--tools-dir`; key from `IMGSTOW_ACCESS_KEY`
  (env only, never argv) or generated per start; sign-in link with the key in the URL
  fragment printed to stdout only, never logged). Smoke test runs the real binary over
  TCP with real libvips (sign-in, policy 403, scan, timeline, JPEG thumbnail, original
  unchanged) and checks that 0.0.0.0 is refused. Workspace: 77 tests pass.
  `tool_version` now cuts "Copyright ..." (changes the generator string once).
  Open: no lock against two processes on one data directory yet.
- `apps/web` (step 7, done): Svelte 5.61 (runes) + TypeScript 6.0 strict + Vite 8, exact
  versions pinned, `package-lock.json` committed, Node >= 22.12 (local: 26.15).
  TypeScript 7 was not taken because typescript-eslint 8.76 supports < 6.1.
  Sign-in (`#key=` fragment posted once and removed from the address bar, or key form),
  skippable onboarding (library + folder, scan starts immediately), top bar, sidebar
  (folders with read-only/offline/last scan, rescan, add folder, missing media tools),
  virtualized grid (listbox with `aria-activedescendant`, arrow/page/home/end keys,
  keyset paging while scrolling, placeholder for undecodable files, video duration badge,
  offline marker not colour-only), details panel (capture time as recorded + offset +
  source, dimensions, size, camera, lens, GPS, codecs, copies with presence/availability/
  hash), status bar (count, job progress, cancel, problems dialog), settings dialog
  (system/light/dark, language auto/en/de-CH, thumbnail size, reset; stored settings are
  validated field by field). i18n with typed keys (en, de-CH; Swiss spelling checked).
  Own design tokens (warm white / anthracite-navy, petrol accent), own logo and line icons.
  API types generated from `docs/api/openapi.json` by `scripts/gen-api-types.mjs`
  (own script: openapi-typescript requires TypeScript 5); `npm run check:api` detects drift.
  Desktop folder picker via `@tauri-apps/api` `invoke('select_folder')` only inside Tauri.
  Checks: `npm run check` (svelte-check, 0 warnings), `npm run lint`, `npm test`
  (23 unit tests: API client, grid windowing/navigation, i18n completeness, formatting,
  settings fallback), `npm run build` (96 KB JS, 34 KB gzip).
  Verified in headless Chromium 159 against the real server (CDP script, not yet in the
  repo): sign-in link, key removed from URL, cookie not readable by JS, 46-item library,
  selection by click and keys, details, dark mode, de-CH, no CSP violations or exceptions
  (only the expected 422 for the two broken fixtures).
- `apps/desktop` (step 6b, done): Tauri 2.13.1 host (`imgstow-desktop`, excluded from
  `default-members` because it needs the system WebView). Starts the same host wiring as
  the server on `127.0.0.1:0` with `FolderPolicy::AnyLocalFolder`, data in the OS app
  data dir (Linux: `~/.local/share/imgstow.desktop`), bundled tools from
  `<resources>/tools` if present. Window loads the sign-in link (fresh key per start);
  navigation restricted to that origin; the only IPC command `select_folder`
  (tauri-plugin-dialog 2.9) is declared in `build.rs` and granted by
  `capabilities/main.json` to `http://127.0.0.1:*` only (`local: false`). CSP comes from
  the API. Icons generated from `icons/app-icon.svg` (own design) with `tauri icon`.
  Verified on Arch/WebKitGTK 2.54.5: window starts, embedded API listens, the UI signs in
  by itself ("session created" 0.4 s after start). The user confirmed the native folder
  dialog works. NOT yet verified: bundling/installers, Windows/macOS.
  Identifier `imgstow.desktop` is provisional (product decision).
- API: sign-in success/failure is logged (without the key). `web::serve` additionally
  refuses `..`, `.`, `\` and `%` in UI paths (rust-embed already blocks traversal;
  test covers a real file next to dist/).
- Folder tree (LIB-02, pulled forward from M1 on user request after a first real test:
  all photos appeared in one flat list). Migration `0002`: `asset_locations.parent_path`
  (backfilled, indexed with the root) and `metadata_version`.
  `GET /api/v1/folders/{id}/tree` returns the real folders with direct and total counts
  of present files; `GET .../assets?folder=&path=&recursive=` filters the timeline
  (keyset paging kept; two static queries so the index range scan stays usable; LIKE
  patterns escaped). Folder views list present files only; the library view still shows
  missing ones as unavailable. UI: expandable tree per referenced folder with its full
  path visible, breadcrumb header, "Include subfolders" switch (setting, default off),
  empty state for folders with media only below.
- File-time capture times are now stored in the local zone offset at that instant (jiff
  1.1, `application::localtime`), not UTC. `scan::METADATA_VERSION` (1): a rescan
  re-reads metadata of unchanged files with an older version without re-hashing and
  without counting them as updated, so existing catalogs pick up the change.
- Housekeeping: `.gitignore` (target/ was accidentally committed in dd251a9 and is now
  untracked), `rustfmt.toml` (max_width 120), whole workspace formatted, clippy clean.

Workspace members: domain, application, catalog, storage, metadata, media, api,
apps/server, apps/desktop, tests/integration (default-members exclude desktop).
Building the server with the UI: `npm ci && npm run build` in `apps/web` first (release
builds embed `apps/web/dist` at compile time).

## Next steps (planned design)

1. DONE — `crates/catalog`: sqlx 0.9 SQLite, runtime queries (no compile-time DATABASE_URL),
   `migrations/0001_init.sql`: libraries, storage_roots, assets, asset_locations
   (UNIQUE(root, relative_path), collision_key, modified_at_ns INTEGER, last_seen_job,
   presence), derivatives(library_id, sha256, variant, status, generator, error),
   jobs, job_issues(severity), audit_events. Keyset pagination on (capture_sort DESC, id).
2. DONE — `crates/storage`: filesystem adapter; canonicalize, confine to root (no symlink
   escape), walkdir without following links, skip hidden/system files, streaming SHA-256.
3. DONE — `crates/metadata`: kamadak-exif (DateTimeOriginal+OffsetTimeOriginal, make/model/lens,
   orientation, GPS), `vipsheader` for dimensions, `ffprobe -i file:<abs>` JSON for video.
4. DONE — `crates/media` (PoC finding: the local libvips 8.19 has `dcrawload` based on
   LibRaw, so RAW may go through `vipsthumbnail` directly instead of `dcraw_emu`; verify
   orientation and output with a real RAW sample before deciding): subprocess backends with argument lists, timeouts, kill-on-drop:
   `vipsthumbnail` (auto-rotate, `[Q=82,strip]`), RAW via `dcraw_emu -w -h -T -Z -`
   then vips (unverified: no licensed RAW fixtures reachable), video poster via
   `ffmpeg -nostdin -i file:<abs> -frames:v 1`. Rationale: crash isolation for untrusted
   media (ADR to write).
5. DONE — `crates/api`: axum 0.8, `/api/v1`, utoipa OpenAPI + drift test against
   `docs/api/openapi.json`. Auth M0: access key -> session cookie (HttpOnly,
   SameSite=Strict), Host allow-list (DNS rebinding), Origin check + custom header on
   mutations, loopback-only bind. SPA embedded via rust-embed from `apps/web/dist`.
6. DONE — `apps/server` (clap: --data-dir, --bind 127.0.0.1:8787, --media-root allow-list,
   prints login URL with key in fragment). `apps/desktop` Tauri 2.13: embedded API on
   127.0.0.1:0, window loads it with bootstrap key; single command `select_folder`
   granted to the loopback origin only.
7. DONE — `apps/web`: Svelte 5 + TS strict + Vite; onboarding, sidebar, virtualized grid,
   details panel, job status bar, i18n en + de-CH, dark/light/system.
8. DONE — Docs: README, CONTRIBUTING, SECURITY, development program (requirement IDs,
   status, M1 plan), traceability matrix, PoC results with measurements, architecture
   overview + data model (mermaid), ADRs 0001-0010, threat model (T-01..T-23), design
   concept + clickable wireframes (`docs/design/wireframes/index.html`), license
   inventory. CI: `.github/workflows/ci.yml` (web checks; Arch container with media
   tools, clippy, tests, desktop build; macOS/Windows core tests; cargo-deny via
   `deny.toml`), actions pinned by SHA, `.gitattributes` forces LF.

## M1 — next (order and details in development-program.md "M1 plan")

DONE (PR #2 merged, then branch `claude/m1-job-history`): scan throughput (in-process JPEG/PNG/GIF
headers, bounded parallel scan, non-blocking thumbnail pre-generation; 200 JPEGs
16.8 s → 0.23 s, 200 HEIC 2.4 s); data-dir lock + 0700 + UNC refusal + desktop start
error dialog; job progress via SSE (`/libraries/{id}/events`, polling only as fallback);
scan history dialog (status bar → history icon) (PR #3); timeline by local day with
year/month/day sections, newest/oldest, photo/video filter, random access by day +
offset, day-count table, 100k/1M benchmark (ADR 0011, PR #4); stars, favourites,
picks/rejects and hierarchical tags with multi-select, keyboard marks (0-5, F, P, X, U),
batch changes with revisions and a conflict dialog, rating/mark/tag filters, tag tree,
`assets` SSE event (ADR 0012, PR #5); albums in nested album folders with revisions,
safe deletion, add/remove from the details panel, `albums` SSE event (ADR 0013,
PR #6); smart albums as typed, parameterized rules with facets, live match count and
revisions (ADR 0014, PR #7); trash at catalog level with retention, restore, removal
for good and excluded files so rescans leave removed media out (ADR 0015, branch
PR #8); managed folders and imports with plan (dry run), per-file journal, recovery
and resume (ADR 0016, PR #9); bit-identical duplicates with comparison, suggestion,
keep-and-trash with merged organisation and "intended" groups (ADR 0017, branch
PR #10); metadata-only export with manifest, JSON/CSV and XMP sidecars, atomic and
recoverable (ADR 0018, PR #11); browser E2E suite with Playwright in `tests/e2e` and CI,
decode limits (pixels, bytes, FFmpeg max_pixels, libvips untrusted loaders blocked
except for RAW) and two client fixes for jobs that finish before their start response
(ADR 0019, PR #12); text search with an FTS5 trigram index over names, folders, tags,
albums, cameras and lenses (ADR 0020), benchmarks with 100'000 real files in
`tests/benchmarks` (scan 106 s, rescan 8.4 s, 43 MiB, warm start ~20 ms, search p95
≤ 124 ms, scrolling 16.7 ms p95 with thumbnails), fix for the quadratic first scan
(collision check query plan), M1 exit report `docs/planning/m1-exit-report.md`
(branch `claude/m1-exit`). **M1 gate met on Linux.**
Then (decision 2026-12-18: complete M1 before M2): descriptive metadata from XMP,
IPTC-IIM and sidecars (ADR 0021, PR #14); applying an export to a library, matched by
content checksum, with preview, modes and only-add semantics (ADR 0022, branch
PR #15); full export with originals, verified by checksum (ADR 0018 update, branch
`claude/m1-full-export`, PR #16); manual album order and covers with drag and drop,
export and roundtrip (ADR 0023, branch `claude/m1-albums-list`). Merged as PR #17.
Smart album criterion "import source" (source folders of imports, ADR 0014 update,
branch `claude/m1-import-source`). List view (grid/list switch, `claude/m1-list-view`), which completes item 13.
Scan pause/resume with per-file checkpoints and filter rules per folder (ADR 0024,
migration 0015, branch `claude/m1-scan-control`), merged as PR #20. Resource limits (`--scan-workers`, `--thumbnail-workers`,
`--cache-size-mb`), LRU thumbnail cache budget and runtime metrics (`/system/metrics`,
settings "Performance"; ADR 0025, branch `claude/m1-perf-limits`), merged as PR #21.
Periodic reconciliation: automatic rescans per folder (ADR 0026, migration 0016,
branch `claude/m1-auto-scan`). A native file system watcher (crate `notify`) is open
and waits for the user's decision on the new dependency.
Merged as PR #22. Checks before writing (STO-01.2, ADR 0027, branch
`claude/m1-storage-checks`): identity marker `.imgstow/root-id` in managed folders,
no implicit work area when staging, write probe, free space with a 256 MB reserve
(statvfs via `rustix`, Linux/macOS).
Merged as PR #23. Deleting files from managed folders on explicit request (LIB-03.6,
ADR 0028, migration 0017 `file_deletions`, branch `claude/m1-managed-delete`): option in
the removal confirmation with count and size, marker and size/time check, journal,
media with a failed deletion stay in the trash. Item 15 complete.
Merged as PR #24. Integrity report (OPS-01.3, ADR 0029, migration 0018
`integrity_findings`, branch `claude/m1-integrity`): read-only job comparing catalog and
folders (missing, changed, damaged with content check, unlisted, offline, foreign
folder, catalog), findings with suggestions, Settings «Library check». Item 16 complete.
Merged as PR #25 (with a client fix: job lists were read before an `await`, so a fast
job's final event was overwritten). Browser upload (IMP-01, ADR 0030, branch
`claude/m1-upload`): files staged in `<data>/uploads/<id>/`, then the ordinary import
plan; «Files from this computer» and drop on the window. Item 17 complete.
Next: items 14 (rest)–18 of "Completing M1" in the development
program, then M2. Item 18 (desktop E2E, branch `claude/m1-desktop-e2e`):
`tests/desktop/smoke.mjs` speaks WebDriver to tauri-driver with Node's fetch; CI job
`desktop-e2e` on Ubuntu (`webkit2gtk-driver`, `xvfb`, `cargo install tauri-driver
2.2.0`). Arch has no WebKitWebDriver, so it runs in CI only. The window is driven
by page script only: WebKitWebDriver's element lookup and element references fail
under Tauri's `freezePrototype` (kept on).
Merged as PR #27. Native folder watcher (LIB-01.4, ADR 0031, `notify` approved by the
owner, branch `claude/m1-watcher`): folders with automatic rescans are watched; after
5 s without changes an incremental scan starts. CAT-07 network mounts and the NAS test
moved after M2 with the owner's agreement. M1 is complete apart from those.
Merged as PR #28 (plus #29: catalog write transactions with `BEGIN IMMEDIATE`). Product
license: AGPL-3.0-only, chosen by the owner (ADR 0032, branch `claude/license-agpl`);
the web UI links to the source (section 13).

## Environment notes

Native tools needed locally: libvips (vipsthumbnail, vipsheader; HEIF module),
LibRaw tools (dcraw_emu), ffmpeg/ffprobe, exiftool (fixtures), WebKitGTK 4.1 for Tauri.
On Arch Linux: `pacman -S libvips libraw ffmpeg perl-image-exiftool webkit2gtk-4.1`
(package names to verify).

Local check (2026-12-17, Arch Linux): Rust 1.100.1 from the Arch package (no rustup; equals
the pin), Node 26.14 (not 22), libvips 8.19
with HEIF loader, LibRaw 0.22.3 (`dcraw_emu` present), ffmpeg/ffprobe 9.1, WebKitGTK 4.1
2.54.4, sqlite3 3.54. exiftool 13.68 installed by the user on 2026-12-17 (`pacman -Syu perl-image-exiftool`; system
update brought WebKitGTK 2.54.5 and Node 26.15, Rust stayed 1.100.1; all tests still pass).
