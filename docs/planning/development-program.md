# Development program

Source of requirements: [docs/prompts/imgstow-implementation.md](../prompts/imgstow-implementation.md)
(the specification, kept unchanged). This file is the living plan: milestones, epics,
requirements with stable IDs, dependencies, acceptance criteria and status. Code and
test evidence per requirement: [traceability.md](traceability.md). Session handover
notes: [HANDOFF.md](HANDOFF.md).

Last update: 2026-12-20 (M3 plan).

## Status values

| Status | Meaning |
| --- | --- |
| Planned | not started |
| In Progress | partly implemented; the row says what is missing |
| Implemented | executable code exists, evidence is manual or indirect |
| Verified | concrete automated test or recorded test run (see traceability) |
| Blocked | waiting for a decision or an external dependency (named in the row) |

## Requirement IDs

- IDs from the specification are kept (`DEP-01`, `LIB-02`, `SEC-01` …). Where one
  specification ID covers several independent requirements it is refined with a
  dotted suffix in the order of its bullets (`LIB-02.2` = second bullet of LIB-02).
- Sections of the specification without IDs get new prefixes: `ARC` (architecture
  principles, §3/§4), `CAT` (domain model and consistency, §5), `API` (interfaces, §4),
  `UX` (§11), `PERF` and `QA` (§12), `LEG` (licenses, §2/§4), `PKG` and `DOC` (§14).
- IDs are never reused or renumbered; removed requirements stay with status and reason.

## Milestones

| Phase | Gate (from the specification) | Status |
| --- | --- | --- |
| M0 Foundation | media slice and real decode/preview demo on the target platforms as far as runners exist; deviations documented; license inventory; PoC results; tracking | **Gate met on Linux** (2026-12-17): slice verified on Arch Linux locally and in CI; macOS/Windows build and test in CI without media tools; installers and native tool bundles open (see [poc-results.md](poc-results.md)) |
| M1 Library | 100k catalog test, existing folder unchanged, idempotent re-import, offline drive safe, start/search benchmark, E2E | **Gate met on Linux** (2026-12-18): every criterion has evidence, see [m1-exit-report.md](m1-exit-report.md); open items listed there |
| M2 Photo | original hash identical, undo/redo, recipe restart, preview/render golden tests, format matrix, real export file | **Gate met on Linux** (2026-12-20): every criterion has evidence, see [m2-exit-report.md](m2-exit-report.md); RAW unverified, open items listed there |
| M3 Video | original unchanged, decode/probe/output validated, cancel/retry/resource tests | **Gate met on Linux** (2026-12-20): every criterion has evidence, see [m3-exit-report.md](m3-exit-report.md); open items listed there |
| M4 Storage & Import | S3 contract (+ authorized bucket optionally), retry/crash/SHA/migration, Takeout and Apple fixtures, PhotoKit test | **Gate met on Linux** (2026-12-20): every criterion has evidence, see [m4-exit-report.md](m4-exit-report.md); real bucket, PhotoKit and OAuth stated as limitations; open items listed there |
| M5 Family & Server | ≥ 2 users concurrently, negative access tests, conflicts, consistent restore, Docker smoke, version compatibility | **Gate met on Linux** (2026-12-21): every criterion has evidence, see [m5-exit-report.md](m5-exit-report.md); OIDC and publishing the image stated as limitations by decision; open items listed there |
| M6 Web & Cloud-ready | cloud profile with test tenants, cross-tenant tests, auth/TLS configuration | **Gate met on Linux** (2026-12-21): every criterion has evidence, see [m6-exit-report.md](m6-exit-report.md); nothing deployed or published, by decision; open items listed there |
| M7 Beta | release checklist, artefacts (or explicitly blocked), no critical security/data-loss bugs, open risks transparent | In Progress (plan, see [M7 plan](#m7-plan)) |

### M1 plan (done)

Order chosen by risk and dependency:

0. DONE — Scan throughput (PoC finding): in-process headers for JPEG/PNG/GIF, bounded
   parallel processing, non-blocking thumbnail pre-generation (first scan 16.8 s →
   0.23 s for 200 JPEGs, see poc-results).

1. DONE (partly) — exclusive lock per data directory; new data directories `0700`
   (desktop app data dir always); Windows UNC paths refused; desktop shows start
   errors in a dialog (CAT-07). macOS/mapped-drive detection open (see CAT-07).
2. DONE — job events via SSE instead of polling (API-02); scan history view
   (LIB-02.3, job part).
3. DONE — timeline grouping by year/month/day, newest/oldest, photo/video filter,
   random access by day + offset, 100k/1M synthetic catalog benchmark (LIB-02.1,
   LIB-02.4, PERF-01, PERF-03; ADR 0011). Open: search (LIB-03.3), scaled scrolling
   beyond browser height limits.
4. DONE (partly) — stars, favourites, picks/rejects, hierarchical tags; multi-select
   (Ctrl/Shift, Ctrl+A), keyboard marks, batch changes of up to 5000 media in one
   transaction with revisions and visible conflicts, confirmation above 20 media,
   filters and a tag tree (LIB-03.2, LIB-03.4, CAT-06; ADR 0012). Albums in nested
   album folders, media in several albums, revisions for rename/move/delete, safe
   deletion (LIB-03.1; ADR 0013). Smart albums as typed, parameterized rules (kind,
   formats, capture period, cameras, lenses, location, rating, favourite, flag, tags,
   availability, storage roots) with a live match count and revisions (LIB-03.2;
   ADR 0014). Open: manual album order and covers, indexes for rating/favourite
   filters at 1M, the smart album criteria "edited" (M2) and "import source" (item 6).
5. DONE — trash at catalog level: move to trash, restore, remove for good, empty,
   retention per library (default 30 days) with a background purge, excluded files so
   a rescan leaves removed media out while unchanged; files are never touched
   (LIB-03.6; ADR 0015). The intent/journal protocol (CAT-05) moves to item 6, with
   the first operations that write files.
6. DONE — managed folders and an import wizard: plan (dry run) with counts, sizes,
   duplicates and renamed files, then a copy through a per-file journal (staging,
   checksum verification, publish without replacing, catalog commit) with recovery
   at start and resume; sources are only read (LIB-01.2, IMP-01, CAT-05; ADR 0016).
   Open: drag and drop/browser upload, MTP/PTP, later re-verification of managed
   files.
7. DONE — bit-identical duplicates by hash: computed groups with comparison and a
   suggestion, keep one and trash the others (with merged organisation), mark as
   intended (LIB-03.5 first part; ADR 0017). Similar photos by perceptual hash follow
   in M2.
8. DONE — metadata-only export as a durable job: manifest with checksums, JSON
   Lines, CSV, albums, smart albums and one XMP sidecar per file, written atomically
   outside the library folders (LIB-04.4 metadata part, LIB-04.2 protected area;
   ADR 0018, `docs/formats/export-v1.md`). Open: applying an export to a library
   (roundtrip into a catalog), full export with originals, sidecars next to managed
   files with merge (LIB-04.3).
9. DONE — automated browser E2E suite with Playwright in `tests/e2e`, run in CI
   against the real server and reproducible media (QA-04); decode limits for
   untrusted media: pixel and byte limits before decoding, FFmpeg `-max_pixels`,
   libvips untrusted loaders blocked except for RAW, two decoder threads (SEC-01.3;
   ADR 0019). Open: desktop E2E, per-process memory caps, fuzzing (QA-06).
10. DONE — M1 exit: text search over file and folder names, tags, albums, cameras
   and lenses with an FTS5 trigram index, combinable with every filter and view
   (LIB-03.3, PERF-03; ADR 0020); benchmarks with 100'000 real files for scan,
   rescan, memory, warm start, search and scrolling with real thumbnails
   (`tests/benchmarks`, PERF-01/02/04); the quadratic first scan they exposed was
   fixed (collision check query plan). Exit report: [m1-exit-report.md](m1-exit-report.md).
11. DONE — descriptive metadata: title, description, creator, copyright, keywords and
   rating from XMP and IPTC-IIM in JPEG, PNG and WebP and from XMP sidecars, kept
   current when a sidecar changes, searchable, shown in the details; never written
   and never overriding imgstow's own marks (LIB-04.1; ADR 0021).

**Completing M1** (decided 2026-12-18: close the open M1 items before M2). Order:

12. DONE — export roundtrip: an imgstow metadata export is checked against its
    manifest and applied to a library as a job, media matched by content checksum
    (also renamed or moved files), with a preview, `fill` and `export_wins` modes for
    marks, albums and smart albums added by structure and name, and every left-out
    medium listed; only adds, idempotent (LIB-04.4; ADR 0022).
12b. DONE — full export: the metadata export plus a copy of every original in the
    library's folder layout, read back and verified by checksum, unreadable files
    skipped with a warning; it applies like a metadata export (LIB-04.4; ADR 0018
    update). Sidecars next to managed files with merge
    (LIB-04.2/04.3, milestone M1/M2) follow in M2 with the editor, which writes XMP.
13. Albums and grid: manual album order and a cover (LIB-03.1, DONE: ADR 0023), smart album
    criterion "import source" (LIB-03.2, DONE: ADR 0014 update), list view (LIB-02.4,
    DONE: one medium per row with thumbnail, name, capture time, format with
    dimensions or duration, marks and availability; same windowing, keys,
    selection and drag and drop as the grid; remembered per browser).
14. Scans: pause and resume with checkpoints, include/exclude filters (LIB-01.4, DONE:
    ADR 0024; paused and interrupted scans continue as the same job, filter rules per
    folder never mark left-out media missing), periodic reconciliation as the
    fallback (DONE: ADR 0026, automatic rescans per folder), a native watcher where
    reliable (open: needs a dependency decision on `notify`) (LIB-01.4);
    configurable worker and cache limits, metrics (PERF-05, DONE: ADR 0025; worker
    options, LRU thumbnail cache budget, cached thumbnails without waiting, metrics
    endpoint and settings view).
15. Managed storage: removing files from managed folders through the journal
    (LIB-03.6, DONE: ADR 0028; explicit option on removal, marker and size/time
    check, journal `file_deletions`), free space, permission and volume checks before writing (STO-01.2,
    DONE: ADR 0027; identity marker, write probe, free space on Linux/macOS).
16. Integrity report with safe repair suggestions (OPS-01.3, DONE: ADR 0029;
    read-only job, findings with suggestions, Settings «Library check»).
17. Browser upload and drag and drop into a managed folder (IMP-01, DONE: ADR 0030;
    staged upload feeds the ordinary import).
18. Desktop E2E on Linux (QA-04; DONE: `tests/desktop/smoke.mjs` over WebDriver,
    CI job on Ubuntu with `webkit2gtk-driver` and `tauri-driver`; no npm packages).

Moved out of M1 with reason: MTP/PTP import (M4, with the device and cloud import
adapters); CAT-07 network mounts on macOS and Windows (blocked on an FFI decision,
see CAT-07); fuzzing (QA-06, M2 with the editor's parsers); benchmarks with real
camera files at scale (needs files from the owner); edit revisions in CAT-06 (M2);
LIB-01.3 test with a real NAS (needs the owner's NAS). The owner agreed on
2026-12-19 to move the CAT-07 network mounts and the NAS test after M2.

### M2 plan (done)

Gate (specification §15): original hash identical, undo/redo, recipe restart,
preview/render golden tests, format matrix, real export file. Order:

1. DONE — Viewer (LIB-02.5, PR #31): full-size preview derivative (longer edge 2048 px, cached like
   thumbnails), full screen, zoom and pan, next/previous, filmstrip, slideshow, video
   playback of browser-playable originals (range requests), compare two media.
2. DONE — Render engine (EDIT-01, ADR 0033, PR #32; `POST /assets/{id}/edit-preview`): libvips (subprocess) decodes the original with
   orientation applied into a 16-bit or float intermediate at the needed size; the
   edit operations run in Rust on linear float pixels (no new dependencies, untrusted
   formats are still decoded out of process); libvips encodes the result. The same
   code renders preview and export, so both match; golden tests on synthetic images.
3. DONE — Edit recipes and revisions (CAT-06, EDIT-01, ADR 0034): versioned, deterministic recipe JSON
   per asset, revisions (undo/redo across restarts), reset, several variants;
   original byte-identical; smart album criterion "edited" (LIB-03.2).
4. DONE — Editor UI (`Editor.svelte`; from the viewer with «Edit» or `e`): geometry (rotate, flip, straighten, crop with aspect ratios), light,
   colour (temperature/tint, saturation, vibrance, black and white, curves), details
   (sharpen, noise reduction, vignette), live histogram, numeric inputs, reset per
   control, before/after, classic auto tone.
5. DONE — Export of edited photos (EDIT-01; ADR 0035; from the editor and from a selection): JPEG, PNG, TIFF, WebP; size, quality, colour
   profile (sRGB), metadata options incl. removing GPS; never over an original.
   DONE also: the grid, filmstrip and viewer show the edit, the editor compares
   with the original (ADR 0036).
6. DONE — Presets (EDIT-01, ADR 0037): save the look (without geometry) in the editor, export and import as
   JSON files, apply in the editor or to a selection as a job (`apply_preset`); each photo keeps its
   geometry and gets a revision it can undo on its own.
7. DONE — Format matrix (MED-01.1/.2): fixtures for WebP, TIFF (8 and 16 bit), GIF (animated), HEIC;
   reading, orientation, thumbnails and edits tested per format; RAW stays "unverified" until
   licensed samples exist; public support matrix in `docs/formats/support-matrix.md`.
8. DONE — XMP sidecars (LIB-04.2/04.3, ADR 0038): rating, flag, favourite and tags merged into
   sidecars next to files in managed folders (atomic, unknown namespaces kept, three-way merge of
   rating and keywords, unsafe sidecars left unchanged with the reason shown); referenced folders
   keep the marks in the catalog and in exports.
9. DONE — Similar photos (LIB-03.5, ADR 0039): dHash of every photo computed in the
   background from the original, exact grouping by multi-index hashing at two levels
   (≤ 6 and ≤ 11 bits), chosen photos to the trash, groups marked as checked; nothing
   is chosen automatically.
10. DONE — Map view (LIB-02.6, ADR 0040): markers grouped per zoom on an offline world
    outline (Natural Earth); OpenStreetMap, swisstopo or a custom provider only after the
    owner's choice in the settings; a marker opens its place as a timeline (`area` filter).
11. DONE — Fuzzing (QA-06, ADR 0041): property tests with `proptest` for XMP, IPTC, EXIF
    containers, sidecar merges, tool output, paths, tags, search, filter patterns, map
    areas and tile URLs; found and fixed a sidecar merge that never settled for tags
    with `|`.

M2 exit report: [m2-exit-report.md](m2-exit-report.md) (two gate tests added while
closing: restart of the server between edits, preview equals export).

### M3 plan (done)

Gate (specification §15): original unchanged, decode/probe/output validated,
cancel/retry/resource tests. Order:

1. DONE — Video format matrix and playback decision (MED-01.3, VID-01.1, ADR 0042): fixtures
   for MOV (H.264/AAC), WebM (VP9/Opus), MKV (HEVC/AAC), AVI (MJPEG/PCM), 10-bit H.264
   and a truncated file; container and codecs read separately, poster frames per
   container; decoders of the installed FFmpeg detected and missing ones named in the
   details; each video is played from its original, from a converted preview or not
   at all; MOV originals are served as MP4.
2. DONE — Converted previews (VID-01.1, VID-01.3, ADR 0042): WebM with VP9 and Opus for every video the
   browser cannot play, made in the background with progress, cancel, time limit,
   thread and size limits and a checked result, cached with the thumbnails; the
   viewer falls back to it when the browser fails on an original.
3. DONE — Video edits (VID-01.2, CAT-06, ADR 0043): trim start and end, turn, flip and mute as
   part of the versioned recipe with the revisions of M2 (undo/redo, restart);
   video editor with trim sliders, «Start here»/«End here» (I/O), «Play clip»;
   grid posters from the clip's start, turned and flipped; viewer and editor
   show the edit live in the browser.
4. DONE — Video export and conversion (VID-01.2, VID-01.3, ADR 0044): a job converts the
   selected videos with their edit into MP4 (H.264/AAC), WebM (VP9/Opus) or WebM
   (AV1/Opus), offered only when the installed FFmpeg has the encoders; size,
   quality and sound chosen by the user; progress within each video, cancel
   (nothing kept), retry of the failed videos; hidden partial folder, every file
   checked with ffprobe (codecs, sound, size, duration); never over an original.
5. DONE — Live Photos and Motion Photos (MED-01.3, LIB-02.5, ADR 0045): photo and
   short video with the same name in a folder grouped as one medium (the video
   stays an asset, left out of listings and counts, follows its photo into the
   trash), pairs found again after each scan and import; Motion Photos read
   from their XMP and checked for an MP4 at the announced place, the video
   copied into the cache on first play; «Live» badge, «Play motion» (`m`).
6. DONE — Robustness (VID-01.3, ADR 0046): FFmpeg and ffprobe open videos only
   as local files with the demuxers of the cataloged containers; hostile files
   (empty, noise, text, a photo, playlists and concat lists naming other files,
   frames beyond the pixel limit, names that look like options or URLs) with the
   real tools; fake tools that hang, crash, flood their output, lie about
   success or report nonsense progress; an export stuck in FFmpeg stopped at its
   time limit and retried. M3 exit report:
   [m3-exit-report.md](m3-exit-report.md).

### M4 plan (done)

Gate (specification §15): end-to-end S3 contract (+ an authorized real bucket
optionally), retry/crash/SHA/migration, Takeout fixtures, Apple export fixtures
and a macOS PhotoKit test, real OAuth integration as far as authorized,
otherwise the limitation stated clearly. Owner decisions (2026-12-20): S3 tests
against an S3 server in the test process (`s3s-fs`), no real AWS bucket for
now; Google Takeout now, Picker API later; Apple export folders now, PhotoKit
later. Order:

1. DONE — S3 foundation (STO-02, QA-03, ADR 0047): bucket or prefix of S3 and
   S3-compatible services cataloged read-only through the AWS SDK for Rust
   (rustls with ring); connection in the catalog, key in a protected file per
   root and never in API, logs, audit or exports; access checked before
   anything is kept; endpoint policy against SSRF (https, no link-local or
   metadata addresses, checked again on every DNS lookup); paged listing with
   folder rules and sidecars; originals downloaded once into a bounded cache,
   hashed on the way and reused while size and ETag match; plain error texts;
   «Add S3 storage» in the sidebar; contract, HTTP, application and browser
   tests against the in-process S3 server.
2. DONE — S3 as managed storage (STO-02, IMP-01, ADR 0048): an empty bucket
   or folder set up as managed storage with an identity marker; imports
   staged locally and verified, uploaded with SHA-256 checksums (in parts
   above 16 MiB) and `If-None-Match: *`, so nothing is replaced and half
   uploads stay invisible; a retry after a crash recognises its own upload;
   uploads become the cached original (no download); the source's time for
   media without a capture time; sidecars written whole; purging deletes only
   the checked object; import target chosen when there are several.
3. DONE — Storage modes, migration and replication (STO-03, ADR 0049):
   transfers copy or move the selection or a whole folder or bucket into a
   managed folder or managed S3 storage; planned from the catalog (media and
   bytes, already there, without a reachable copy); the import journal per
   medium, checked against the cataloged SHA-256; the copy becomes another
   location of the same asset with its verification time; sidecars travel
   along; a move deletes only managed sources that still match the catalog,
   never referenced ones; interrupted transfers are recovered at the start
   and continued; reads prefer a reachable local copy. Automatic strategies
   per library (for example replicating every import) are left for later.
4. DONE — Offline copies and pins (STO-03, ADR 0050): media and albums
   pinned for offline use are copied into an offline store keyed by SHA-256,
   checked against the catalog and never trimmed like a cache; media already
   on the store's disk need no copy; every read of an original falls back to
   the offline copy; a sync job runs at start, on pin changes, on additions
   to pinned albums and on demand; storage filter in the timeline (folders,
   buckets, kept offline, not reachable); requests and bytes measured per
   bucket and shown in the settings. Also fixed: copies from S3 into a
   managed folder (filesystem `stage_file`).
5. DONE — Google Takeout import (IMP-03, ADR 0051): archives (ZIP, TGZ)
   in several parts or an extracted export are recognised in the import
   wizard; safe staged extraction into imgstow's data folder (no paths
   outside, no links, size, ratio, entry and space limits, repeats across
   parts); JSON sidecars matched by every known naming rule and decided by
   their title, ambiguities counted and left out; capture time, position and
   description fill what the file does not say; media in the Google Photos
   trash left out; favourites and album folders taken over (existing albums
   of the same name reused); repeats in album folders imported once; the
   extraction removed when the import is over. The Picker API stays open.
6. DONE — Apple export import (IMP-02, ADR 0052): XMP sidecars come along
   with every import (copied as `<name>.xmp` next to the imported file and
   read with it); time and position from sidecars (`photoshop:DateCreated`,
   `exif:DateTimeOriginal`, `exif:GPS*`), as Apple Photos writes a changed
   time or place only there; the photo and video of a Live Photo stay in one
   folder under one name so that they pair; `.AAE` edits left out. PhotoKit
   deferred (native app and permission), the limitation stated.
7. DONE — Own export manifests and further sources (IMP-04, IMP-01; ADR
   0053): a full imgstow export is an import source; its manifest is checked,
   only originals it lists with the same checksum are copied, media from its
   trash are left out, and its organisation is applied afterwards by content.
   MTP/PTP: no native access in M4; devices are imported from the folder the
   operating system offers (GVfs/KIO, Explorer, Image Capture), as the
   specification's honest fallback; the import dialog says how.
8. DONE — Robustness (QA-03, QA-06): the S3 test server injects
   `503 SlowDown` faults; busy services are retried, lasting faults are
   unavailable and leave no partial cache files; an import stopped by a
   failing bucket keeps what it committed and continues without duplicates,
   and does not start while the bucket refuses writes; extracted Takeout
   archives do not outlive their import (crash, discard, sweep at start);
   property tests of XMP dates and positions. M4 exit report:
   [m4-exit-report.md](m4-exit-report.md).

### M5 plan

Gate (specification §15): two or more users at the same time, negative access
tests, conflicts, a consistent restore, a Docker smoke test and version
compatibility. Owner decisions (2026-12-21): local accounts now, OIDC later
(stated as a limitation); restricted share links in M5; Docker images built
and tested in CI for x86_64 and ARM64 but not published before the release
artefacts (M7); TLS through a reverse proxy and, for a NAS without one, built
into the server. The desktop keeps its account-free single-user mode
(IAM-01.1). Order:

1. DONE — Accounts and sessions (IAM-01.2, IAM-01.5, ADR 0054): users in the catalog,
   passwords hashed with Argon2id (RustCrypto `argon2`, no own crypto);
   sessions kept server-side as hashed tokens, rotated at login, with idle
   and absolute expiry, revocable by the user and the administrator; a
   one-time, single-use onboarding token for the first administrator (no
   default password); login rate limits per account and address; password
   change and account management. The server switches from the access key to
   accounts; an existing single-user server becomes the first administrator's.
   Delivered: Argon2id with OWASP parameters, hashing bounded to four at a
   time and equally slow for unknown accounts; sessions as SHA-256 of a
   256-bit token, 7 days idle and 30 days absolute, rotated at sign-in, at
   most 20 per account, ended by sign-out, the session list, a password
   change and administrators; setup link with a one-time token (or
   `IMGSTOW_SETUP_TOKEN`), checked once in one transaction; administrators
   manage accounts and one enabled administrator always remains; 429 after
   20 failures per address or 10 per account; web setup and sign-in pages,
   «Account» and «Accounts» in the settings; the desktop keeps its access
   key. Until step 2, every account sees every library.
2. DONE — Roles per library and their enforcement (IAM-01.3): administrator, editor
   and viewer with explicit rights to import, download, create, change, share
   and delete; physical deletion and storage configuration for
   administrators only. Every application call carries the acting user;
   catalog queries, files, renders, jobs and events are scoped to the
   libraries the user may see. A negative access test runs every route of
   the OpenAPI document as a user without rights (IDOR/BOLA), so a new route
   cannot be missed.
   Delivered (ADR 0055): members with viewer, editor or administrator role
   per library; the creator becomes administrator and one always remains;
   one access rule per route in a middleware that resolves the library from
   the path, fails closed and is checked against the OpenAPI document both
   ways; other libraries answer 404 like missing ones; foreign ids in
   request bodies refused or without effect (transfers, offline pins,
   exports and presets now check them); «People in this library» in the
   settings, the role in the top bar and actions hidden by role. Edit
   presets stay server-wide.
3. DONE — Private and shared libraries, personal marks (IAM-01.4): libraries private
   to one user or shared with members; personal favourites and ratings per
   user (how they meet the XMP sidecar decided in an ADR); shared albums;
   leak tests over thumbnails, search, EXIF, downloads, URLs, API metadata,
   job progress and caches.
   Delivered (ADR 0056, owner decision of 2026-12-21): a library with one
   member is private, with several shared, its albums with it (ADR 0055);
   own stars and favourites per account in the catalog, the shared value
   where an account has none, used by timeline, map, filters and smart
   albums; viewers set only their own, editors also the shared marks that
   alone go into XMP sidecars and exports; flags and tags stay shared. The
   leak checks are the access tests of step 2 over every route plus
   `stars_and_favourites_are_personal`.
4. DONE — Share links (IAM-01.4): album links, read-only, with expiry, revocation
   and the right to download chosen per link; off until a user decides to
   share; tokens stored hashed; a link shows only its album's media, with
   locations left out unless chosen; tests for expiry, revocation and leaks.
   Delivered (ADR 0057): links made by library administrators, 1 to 365
   days, download and locations chosen per link (both off by default);
   256-bit tokens kept as SHA-256 and shown once; the token only in the
   address fragment, exchanged for an `HttpOnly` cookie limited to
   `/api/v1/shared`; every request checks the link again; visitors get
   pictures and video previews without metadata, never originals, file
   names or camera data; wrong tokens count against the address limit.
5. DONE — Remote mode, TLS and Docker (DEP-02, SEC-01.1): addresses other than
   loopback only with accounts and either built-in TLS (rustls, certificate
   and key files) or a trusted reverse proxy with a configured HTTPS address;
   Host and Origin checked against that address, `Secure` cookies; OCI image
   (multi-stage, non-root, media tools included, licence notices); Compose
   example with persistent volumes and a Caddy proxy, without real passwords
   or addresses; CI builds x86_64 and ARM64 (QEMU) and smoke-tests both; no
   publishing; migration and update guide.
   Delivered (ADR 0058): `--public-url` with built-in TLS (rustls and ring,
   PEM files, TLS 1.2/1.3, HTTP/2) or `--trusted-proxy`; otherwise the
   server refuses any address but loopback; the public host and origin join
   the allow-lists, cookies are `Secure`, responses carry HSTS;
   `X-Forwarded-For` only from listed proxies; image in
   `deploy/docker` (Debian trixie slim, libvips and FFmpeg, uid 10001,
   licence texts of all crates); Compose with Caddy in `deploy/compose`;
   CI builds and smoke-tests the image on native x86_64 and ARM64 runners
   instead of QEMU (faster, the real architecture); guide in
   `docs/operations/server.md`.
6. DONE — API compatibility and the desktop as a client (API-04, DEP-03): the server
   states its API version range; clients check it and refuse an
   incompatible server with a plain message; the desktop adds remote
   libraries next to local ones, with a clearly visible context and
   permission boundary and no implicit transfer of private media; remote
   libraries are read-only while the server cannot be reached.
   Delivered (ADR 0059, owner decision of 2026-12-21: a window per server):
   health names `api_versions` and `api_revision`; clients send
   `X-Imgstow-Api` and get a plain 400 `incompatible_client` when they need
   more; the web UI checks health first and explains a page that does not
   fit; the desktop keeps a list of servers (https, or http on loopback),
   checks each over rustls with the system's authorities and opens it in a
   window of its own without native capability, navigation limited to the
   server; the top bar shows the server's host; a lost server makes the web
   UI read-only with a banner until it answers again. Offline copies of
   server media remain open.
7. DONE — Several users at once (DEP-02, API-02): changes of other users arrive as
   catalog events per library; concurrent edits meet the existing revision
   checks and are shown as conflicts, never lost; tests with two and more
   users and clients at the same time.
   Delivered (ADR 0060): the event stream checks session and membership
   before every event, so a removed member hears nothing more; a new
   `library` event (settings, members, roles) lets clients follow a role
   change at once; after a conflict the client reloads the conflicting
   media, so the choice to apply anyway is made on their current state;
   tests with simultaneous requests of two and three people and E2E with
   two browsers.
8. DONE — Backup and restore (OPS-01.1, OPS-01.2): a guided backup of the catalog
   snapshot, recipes, organisation and configuration, credentials kept apart;
   restore on a new installation, verified by counts and hashes; responsibility
   and the 3-2-1 rule documented.
   Delivered (ADR 0061): Settings → Backup for administrators writes a folder
   with a `VACUUM INTO` snapshot and a manifest (size, SHA-256, schema, rows per
   table) into a backup root (`--backup-root`) or allowed folder; offline
   `imgstow-server check-backup` and `restore` into a new data directory check
   hash, integrity and rows before and after, migrate forward and end all
   sessions; S3 credentials are left out and entered again per storage
   (`PUT /folders/{id}/s3-credentials`); `docs/operations/backup.md` with
   responsibilities, 3-2-1 and restore tests.
9. DONE — Robustness and the M5 exit report: Docker smoke and version compatibility
   in CI, crash and conflict tests, the gate checked criterion by criterion.
   Delivered: a catalog written by the M4 server (fixture with its generator)
   is migrated and taken over by the first administrator; two accounts
   writing at once while the server is killed keep every confirmed change
   and a sound catalog; the Docker smoke backs up, checks and restores inside
   the image; the gate is checked in [m5-exit-report.md](m5-exit-report.md).

### M6 plan

Gate (specification §15): a cloud profile with test tenants locally or in a
test environment, cross-tenant tests, auth and TLS configuration, no real
charges or deployment without consent. Owner decisions (2026-12-21):
- tenants are isolated by **one PostgreSQL database per tenant**, with a role
  of its own, and a small operator database that knows only the tenants;
- **full PostgreSQL parity** in M6: a second catalog adapter with its own
  migrations, and the same repository and API tests against SQLite and
  PostgreSQL;
- the deployment template is a **Compose profile** that runs locally as the
  test environment, with test tenants;
- the provided object storage in that environment is the **S3 test server of
  this repository**, started as a small program (no new image, no download);
  tenants may bring their own buckets (BYOS).

Nothing is deployed to a real cloud, and no paid resource is created. The
desktop, the family server and SQLite stay as they are. Order:

1. DONE — Responsive web (UX-08, DEP-04): the same SPA works on phones and tablets.
   - Layout: sidebar as a drawer, top bar and grid that fit narrow screens.
   - Touch: swiping in the viewer, larger targets.
   - Core flows: viewing, uploading from the phone, rating, flagging, albums.
   - Browser E2E in a phone and a tablet viewport, and accessibility checks there.
   Delivered (ADR 0062): below 640 px the sidebar is a drawer behind a menu
   button and the filters fold away; below 900 px the details are an
   overlay; touch targets of 40 px; a tap opens a medium, a swipe moves on, a
   long press starts selecting with a bar for organizing; upload through the
   phone's file picker; E2E `24-responsive` in phone and tablet viewports.
   The editor and the map are not yet arranged for phones.
2. DONE — PostgreSQL foundation (CAT-01, DEP-04; ADR): a PostgreSQL catalog adapter
   behind the existing repository port.
   - Its own migration set, with the type mapping decided in an ADR.
   - One test harness runs the catalog tests against both databases: locally
     a throw-away cluster started with the installed `pg_ctl`, in CI a
     PostgreSQL service container.
   - First slice: libraries, folders, media, scans and jobs.
   Delivered (ADR 0063): the queries are written once (`src/shared`) and
   compiled for SQLite and for PostgreSQL; `migrations/postgres` starts at
   0036 with the same schema (BOOLEAN flags, BIGINT, identity columns,
   PL/pgSQL triggers, search through `pg_trgm` and `unaccent`); collation `C`
   required; write transactions one at a time through an advisory lock. All
   catalog test cases run on both databases, locally with
   `scripts/with-postgres.sh`, in CI against `postgres:16`. Known gaps for
   step 3 are listed in ADR 0063.
3. DONE — PostgreSQL parity: every repository method on PostgreSQL.
   - Covers organisation, edits, imports, exports, transfers, offline copies,
     accounts, members, share links and backups (`pg_dump` based, with the
     manifest of ADR 0061).
   - The API and browser E2E suites run against both databases in CI.
   Delivered in part 3a: the remaining queries run on PostgreSQL. JSON lists
   (`json_texts!`, `json_array_agg!`), distinct id lists, the map grid
   (`FLOOR`, newest id per cell), sums cast to BIGINT and upserts that name
   their table are covered. The API and integration suites run on both
   databases (`IMGSTOW_TEST_CATALOG=postgres`; CI runs them a second time).
   Delivered in part 3b: the server keeps its catalog in PostgreSQL with
   `IMGSTOW_DATABASE_URL` (environment only), `create-database` makes the
   empty database. One server at a time is held by an advisory lock. Backups
   are `pg_dump` archives taken from one exported snapshot; `restore`
   applies them with `pg_restore` in one transaction into an empty database.
   The server smoke test, the S3 restore test and the whole browser E2E suite
   run on PostgreSQL in CI.
4. DONE — Tenants (IAM-01.6; ADR):
   - An operator database with the tenant registry; one database and role
     per tenant, created and migrated by an operator command.
   - Requests are routed by host name. Everything of a tenant is scoped to it:
     catalog, sessions, storage, secrets, caches, jobs and quotas.
   - No deduplication across tenants. The operator gets no way into a
     tenant's data through imgstow; a tenant's first administrator signs up
     with a one-time setup link.
   - Cross-tenant tests over every route (IDOR/BOLA, sessions, share links,
     events, files).
   Delivered (ADR 0064): `imgstow-server cloud` serves every active tenant
   of the operator database at its host, each as an application of its own
   with its catalog in its own database and role (`CONNECT` revoked from
   `PUBLIC`). `tenant create|list|disable|enable` manage the registry;
   creation prints a one-time setup link. Unknown, disabled and missing
   tenants get the same 421. Cross-tenant tests: every protected route with
   the other tenant's ids, sessions, setup tokens, share links, folders and
   a direct connection with the other tenant's role. Quotas follow with
   provided storage (step 5).
5. DONE — Provided storage and BYOS (STO, DEP-04):
   - Each tenant gets managed storage under its own prefix of the provided
     bucket, with credentials of its own.
   - Tenants may add their own buckets under the cloud endpoint policy: public
     endpoints only, no private networks, no plain HTTP.
   - Quotas per tenant, measured bytes and requests.
   Delivered in part 5a (ADR 0065): `tenant storage` gives a tenant a
   prefix of the operator's bucket with a key limited to it; a library
   takes managed storage below it with one request (`provided-storage`,
   one button in the S3 dialog); tenants' own buckets only on public HTTPS
   endpoints, the operator's endpoint trusted. The S3 test server limits
   keys to prefixes as a provider's policy does.
   Delivered in part 5b (ADR 0066): `tenant quota` sets bytes and requests
   per day in the registry, applied within 15 s; the tenant's S3 provider
   refuses requests and uploads beyond them (507 `quota_exceeded`, per
   medium in imports); bytes measured at the provider on opening and
   hourly; usage in `/system` and the settings.
6. DONE — Cloud Compose profile and operations handbook (DEP-04, SEC-01.1):
   - `deploy/cloud` with the server in cloud mode, PostgreSQL, the S3 test
     server and Caddy.
   - Test tenants, auth and TLS configuration.
   - A CI smoke that creates two tenants and checks that they are isolated.
   - A handbook for operators: tenants, backups, updates, secrets and
     limits, with no real hosting.
   Delivered (ADR 0067): `deploy/cloud` with the server in cloud mode,
   PostgreSQL 17 with an operator role made at first start, the S3 test
   server (Dockerfile target `s3-test`, serve mode with a key file read
   again on change) and Caddy with certificates on demand, issued only after
   the cloud host confirms an active tenant (`--tls-ask`). `tenant.sh`
   creates a tenant with its key and prefix; `smoke.sh` runs in CI on
   x86_64 and ARM64 with two tenants through Caddy. Handbook
   `docs/operations/cloud.md`. The server image carries the PostgreSQL
   client 17.
7. DONE — Robustness and the M6 exit report: migration and crash tests on
   PostgreSQL, cross-tenant tests at scale, the gate checked criterion by
   criterion.
   Delivered: the two-person crash test runs on PostgreSQL as well; an
   operator registry of schema 0001 is migrated forward; eight tenants at
   once with every pair checked; a tenant is served only once its creation
   finished, a failed creation is rolled back and an interrupted one removed
   with `tenant discard`. Report: [m6-exit-report.md](m6-exit-report.md).

### M7 plan

Gate (specification §15): the release checklist is complete, the artefacts can be
tested (or are explicitly blocked), there are no critical security or data-loss
bugs, open risks are transparent, and the beta is clearly labelled. Owner
decisions (2026-12-22, ADR 0068):
- artefacts are built in CI from a tag and published as a GitHub **pre-release**;
  the server image goes to **GHCR** under the beta's version, without `latest`;
  nothing is signed without certificates;
- **Linux in full**: an Arch package and a .deb that use the distribution's
  libvips and FFmpeg (no codecs of our own); an AppImage would need bundling and
  is left out for now;
- **Windows and macOS as an early beta**: unsigned MSI and DMG, media tools
  installed with winget or Homebrew, the app says when they are missing;
  bundled LGPL builds come after the beta (LEG-02);
- **no fixed date**: `v0.1.0-beta.1` is tagged when the
  [release checklist](../release/checklist.md) is complete.

Nothing is hosted for real, no certificate is bought and no store listing made.
Order:

1. DONE — Release checklist, version model and the cleanup of M6:
   - one version in every file, checked in CI (`scripts/version.mjs`,
     ADR 0068), now `0.1.0-beta.0`;
   - one's own quick changes went out with an old revision and came back
     as a conflict with oneself (the tag after the stars); they now go out
     one after the other with the revision the previous one confirmed;
   - a browser test for "Use the storage of this service".
2. DONE — Packaging in CI (`release.yml`, ADR 0069):
   - server archives for x86_64 and ARM64;
   - the Arch package and .deb with the distribution's tools;
   - MSI and universal DMG, unsigned;
   - the image on GHCR and a draft pre-release on a tag.

   Each artefact is installed and smoke-tested on its platform, and the
   desktop app checks itself without a window (`--self-test`). The tools
   are also found in Homebrew's and winget's folders and in a `tools` folder
   in the data folder. Install guide: `docs/operations/desktop.md`.
3. DONE — The exit scenario as an automated test (`smoke.rs`, SQLite and
   PostgreSQL to SQLite):
   - a library with marks, tags, album folders, a smart album, photo and
     video edits and the trash is exported in full;
   - the export is checked without imgstow (SHA-256 of every file, copies of
     the originals, XMP sidecars);
   - the old installation is removed, and a new one takes everything in;
   - the originals are unchanged.

   This found a data-loss gap: edits were not exported. Exports now hold the
   recipe in effect of every edited variant, which is applied when the
   export is taken in (LIB-04.4, `export-v1.md`).
4. DONE — SBOM and licence notices for every artefact (`scripts/notices.mjs`,
   ADR 0070); security review against the threat model
   (`docs/security/review-m7.md`):
   - T-11, T-17 and T-46 corrected;
   - a Windows junction test;
   - proxy rate limits required for internet exposure.
5. DONE — User manual in English and German (`docs/manual/en.md`, `de.md`) and
   the capability matrix per platform and operating model
   (`docs/manual/capabilities.md`).
   - Writing the manual found a gap: Windows and macOS had no way to check or
     restore a backup, because `imgstow-server` ships only for Linux. The
     desktop app now does both itself (`--check-backup`, `--restore` into
     its data folder, never over a catalog; `apps/desktop/tests/cli.rs`).
   - The README is brought up to date.
6. DONE — Walk-through of every screen in both languages
   (`tests/e2e/specs/25-walkthrough.spec.ts`): every screen and dialog in
   English and German, photographed for a person to look at, and checked for
   message keys, English left in German and controls without a name. What it
   found, fixed:
   - Server errors showed in English in the German interface. They now lead
     with a translated sentence per error code; the server's message follows,
     marked as English.
   - The editor showed the previous photo's preview and histogram when a file
     could not be read, and offered to export it.
   - The viewer showed a broken image for a file without a preview; it now
     says «No preview», like the grid.
   - Light buttons on the dark viewer had light text («Edit» was hardly
     readable): `.button` sets its colour now.
   - Missing media tools said only «vipsthumbnail missing»; the sidebar now
     says what does not work without each tool and what to do.
   - «Measured since the start» in the settings named nothing; it is
     «Bucket traffic since the start» now.
7. DONE — Test report (`docs/release/test-report-0.1.0-beta.1.md`), release
   notes (`docs/release/notes-0.1.0-beta.1.md`), the security review checked
   again, the checklist closed, and the version set to `0.1.0-beta.1`. The
   owner agreed on 2026-12-22 to tag and publish the pre-release.

## Requirements

### Operating models (§3)

| ID | Requirement | MS | Depends | Acceptance | Status |
| --- | --- | --- | --- | --- | --- |
| DEP-01 | Desktop single-user: installer with all components, folders or managed library, local catalog, embedded non-public API | M0–M7 | ARC-01, SEC-01.1 | app starts without server/account; API on loopback; installer on 3 OSes | Implemented: Linux packages (Arch, .deb) with the distribution's media tools; Windows MSI and macOS DMG as an unsigned early beta without bundled tools (ADR 0069); every installer self-tested in CI; backup and restore from the app (M7) |
| DEP-02 | Family server: headless binary, Docker x86_64/ARM64, Compose, TLS via proxy, multiple users, server owns catalog, API negotiation | M5 | IAM-01, API-04 | Docker smoke; 2 users; clients never touch the DB file | Verified: remote mode, TLS, image and Compose (ADR 0058), API negotiation (ADR 0059), several users at once (ADR 0060), backup and restore (ADR 0061), crash and upgrade tests (M5 exit report); image not published until M7 |
| DEP-03 | Hybrid: several local/remote libraries in one client, visible context switch, no implicit transfer | M5 | DEP-02 | switching libraries; private data stays local | In Progress: servers in windows of their own, read-only while unreachable (ADR 0059); offline copies of server media open |
| DEP-04 | Web and cloud profile: same UI and API in the browser; isolated tenants, PostgreSQL, BYOS | M6 | CAT, IAM-01 | browser E2E; cross-tenant tests | Verified (M6 exit report): same SPA verified in Chromium, the browser E2E suite also on PostgreSQL; PostgreSQL catalog with backups (ADR 0063); tenants with a database and role each, routed by host (ADR 0064); provided storage and BYOS with a prefix and key per tenant (ADR 0065); quotas (ADR 0066); the Compose profile with two tenants through Caddy, smoke-tested in CI (ADR 0067) |

### Architecture (§3, §4)

| ID | Requirement | MS | Acceptance | Status |
| --- | --- | --- | --- | --- |
| ARC-01 | One Rust core for desktop, server and background work | M0 | desktop reuses the server library; no second implementation | Verified |
| ARC-02 | Modular monolith with ports and adapters, acyclic crates | M0 | Cargo dependency graph; adapters replaceable | Implemented (ADR 0001) |
| ARC-03 | No business logic in Tauri commands, HTTP handlers, Svelte components or storage adapters | M0+ | review per change | Implemented |
| ARC-04 | Versioned API and file formats; migration, recovery and exit strategy | M0–M7 | `/api/v1`, numbered migrations, documented export format | In Progress: API and schema versioned; export format M1 |
| ARC-05 | Privacy by default: no outbound connections, works offline | M0+ | no network client in the code base; documented allowed connections | Implemented |
| ARC-06 | Async, bounded, cancellable media processing; small payloads between UI and backend | M0+ | concurrency limits, cancel | In Progress: bounded scan and thumbnail concurrency, cancel; thumbnails never block the scan |

### Domain model and consistency (§5)

| ID | Requirement | MS | Acceptance | Status |
| --- | --- | --- | --- | --- |
| CAT-01 | Entities of §5 with stable IDs not tied to paths | M0–M5 | ER diagram; entities in the catalog | In Progress: Library, StorageRoot, Asset, AssetLocation, Job, AuditEvent, Derivative implemented ([data-model.md](../architecture/data-model.md)); others planned |
| CAT-02 | SHA-256 integrity, path traversal/symlink/collision/reserved-name/Unicode protection | M0 | domain and storage tests | Verified (Unix) |
| CAT-03 | Reconciliation distinguishes unreachable, missing, changed; no purge after a failed scan; external changes keep provenance | M0 | scan tests | Verified (damaged/archived states planned) |
| CAT-04 | ER diagram and migration strategy; catalog authoritative; no large BLOBs; derivatives disposable | M0 | docs + migrations | Implemented |
| CAT-05 | Durable intent/journal protocol (staging, verify, commit, recovery, cleanup) for storage writes | M1 | crash-injection tests | Implemented for imports (per-file journal, recovery at start; crash tests for every state); deletes in managed storage follow with their own journal steps |
| CAT-06 | Optimistic concurrency for assets, albums, edit revisions; visible conflicts | M1 | conflict tests | Implemented (asset marks, tags, albums and edit revisions; ADR 0012, 0013, 0034) |
| CAT-07 | Catalog safety: local FS only, consistent snapshot backup, integrity check, single writer process | M0–M1 | catalog tests | In Progress: exclusive data-dir lock, network-FS refusal (Linux; Windows UNC paths), `VACUUM INTO`, integrity check verified. Open: mapped drive letters (Windows) and macOS network mounts need OS calls through FFI, which `unsafe_code = "forbid"` excludes; options: a safe wrapper crate (e.g. `nix::sys::statfs` on macOS) or a small audited FFI module with an ADR Moved after M2 with the owner's agreement (FFI decision). |

### Library (§6)

| ID | Requirement | MS | Acceptance | Status |
| --- | --- | --- | --- | --- |
| LIB-01.1 | Reference existing folders recursively in place, read-only | M0 | originals byte-identical after scans | Verified |
| LIB-01.2 | Managed library: import copy, configurable organisation, collision detection | M1 | import tests | Implemented (four layouts, numbered names on collisions incl. case variants) |
| LIB-01.3 | Several paths, external drives, OS-mounted NAS; mount failures handled | M0–M1 | offline root stays, items unavailable | In Progress: offline/unreachable verified; test with a real NAS moved after M2 (needs the owner's NAS) |
| LIB-01.4 | Manual rescans, watchers where reliable, incremental scan with checkpoints, filters, progress, pause/resume, error list, no UI blocking | M0–M1 | scan tests, UI | Implemented: manual incremental scan, progress, cancel, issue list, pause/resume with checkpoints and filter rules (ADR 0024), periodic reconciliation (ADR 0026), native watcher with quiet period (ADR 0031) |
| LIB-02.1 | Timeline by year/month/day, correct capture date with fallback and source | M0–M1 | `timeline_groups_by_local_day_with_filters_and_random_access`, `web: timeline.test.ts` | Implemented (ADR 0011) |
| LIB-02.2 | Physical folder tree | M0 | tree and folder filter tests | Verified (pulled forward, ADR 0010) |
| LIB-02.3 | Virtual albums, favourites, trash, import and job history | M1 | `web: jobs.test.ts`, browser check | Implemented: album and smart album views, favourite filter, trash view, import wizard, job history for scans, imports and exports |
| LIB-02.4 | Grid/list, adjustable size, sort/filter, virtualization, range/multi-select, keyboard | M0–M1 | `web: grid.test.ts`, browser check | Implemented: virtualized grouped grid and list view, size, keyboard, sort and filters, range and multi-select |
| LIB-02.5 | Viewer: full screen, zoom/pan, next/previous, slideshow, filmstrip, compare, before/after, pairs | M2 | Done for M2 (viewer, compare, slideshow, filmstrip, before/after, video playback); Live/Motion pairs played in the viewer since M3 (ADR 0045) |
| LIB-02.6 | Map view from GPS with offline fallback; online maps only after consent | M2 | map tests | Done (offline outline, OpenStreetMap/swisstopo/custom after consent, ADR 0040) |
| LIB-02.7 | Show format, dimensions, size, duration, source, storage location, availability | M0 | details panel | Implemented |
| LIB-03.1 | Nested albums, items in several albums without duplicating files | M1 | | Implemented (nested albums and folders, manual order and covers, ADR 0012/0013) |
| LIB-03.2 | Stars, favourites, picks/rejects, hierarchical tags, parameterized smart albums | M1 | | Implemented (all criteria incl. "import source" and "edited", ADR 0034) |
| LIB-03.3 | Indexed search with combinable filters and stable paging | M1 | p95 < 200 ms on 100k | Verified (ADR 0020; names, folders, tags, albums, cameras, lenses; IPTC/XMP descriptions inside files open) |
| LIB-03.4 | Safe batch operations with preview, durable jobs, per-item errors | M1 | | In Progress (rating/tags with preview and per-item conflicts) |
| LIB-03.5 | Duplicates: identical by hash, similar by perceptual hash; never auto-delete | M1/M2 | duplicate tests, similar-photo tests | Done (identical by hash, ADR 0017; similar by dHash, ADR 0039; optional blur metric open) |
| LIB-03.6 | Trash with retention; album/catalog/storage removal distinguished; no physical delete of read-only assets | M1 | | Implemented (catalog-level trash, retention and exclusions, ADR 0015; deleting files from managed folders on explicit request with journal, ADR 0028) |
| LIB-04.1 | Read and normalize EXIF/IPTC/XMP; file date vs capture date; orientation applied once | M0–M1 | metadata tests | Verified: EXIF; title, description, creator, copyright, keywords and rating from XMP, IPTC-IIM and sidecars (ADR 0021). XMP in HEIC/TIFF/RAW/video open |
| LIB-04.2 | Non-destructive metadata changes via catalog and XMP sidecars (protected area for read-only sources) | M1/M2 | export tests | Done (catalog changes; sidecars in exports; sidecars next to managed files, ADR 0038) |
| LIB-04.3 | Respect existing sidecars, keep unknown namespaces, atomic writes | M1/M2 | | Done (three-way merge, unknown content kept, atomic rename, ADR 0038) |
| LIB-04.4 | Metadata-only and full export in documented, versioned formats; roundtrip | M1 | roundtrip test | Verified (metadata and full export, format v1 with edits since M7; roundtrip into a library, ADR 0022; exit scenario into a new installation, M7) |

### Photo and video workshop (§7)

| ID | Requirement | MS | Acceptance | Status |
| --- | --- | --- | --- | --- |
| MED-01.1 | Photos: JPEG, PNG, WebP, TIFF, HEIC/HEIF, AVIF, GIF; unknown formats cataloged with a notice | M0–M2 | format matrix | Done: JPEG, PNG, WebP, TIFF (8/16 bit), HEIC, AVIF, GIF (first frame) verified with fixtures (`docs/formats/support-matrix.md`); unsupported files → placeholder |
| MED-01.2 | RAW (DNG, CR2/CR3, NEF, ARW, RAF, ORF, RW2) with a tested support matrix | M2 | decode tests per camera | In Progress: code path via libvips/LibRaw; **unverified** (no licensed sample), listed as such in the support matrix |
| MED-01.3 | Video containers/codecs, missing decoders reported, Live/Motion Photo pairs | M0–M3 | | Verified: MP4, MOV, WebM, MKV, AVI with H.264, HEVC, VP9, MJPEG verified; missing decoders named (ADR 0042); Live Photo pairs and Motion Photos (JPEG, Motion Photo 1.0 and MicroVideo) grouped and played (ADR 0045) |
| EDIT-01 | Non-destructive editor (geometry, light, colour, details, histogram, presets, preview/export consistency, export) | M2 | golden tests, original hash | Done (M2 gate met, see m2-exit-report.md; ADR 0033–0037) |
| VID-01.1 | Video playback with compatible previews | M3 | | Verified: originals played when browsers support container and codecs, converted WebM/VP9 previews otherwise or when the browser fails (ADR 0042) |
| VID-01.2 | Trim, rotate, convert, export | M3 | | Verified: trim, turn, flip and mute as versioned recipes with editor and live preview (ADR 0043); export into MP4/H.264, WebM/VP9 or WebM/AV1 as offered by the installed FFmpeg, with size, quality and sound (ADR 0044) |
| VID-01.3 | ffmpeg/ffprobe via argument lists, cancel, timeout, resource limits, verified output | M0–M3 | | Verified: probe/poster with argument lists and timeouts; preview conversion with progress, cancel, proportional time limit, thread/pixel/size limits, one at a time, ffprobe check, retry (ADR 0042); export conversion with progress, cancel (nothing kept), thirty-fold time limit, thread and pixel limits, ffprobe check of codecs, sound, size and duration, retry of failed videos (ADR 0044); every FFmpeg/ffprobe input guarded (local file, allowed demuxers only, ADR 0046); robustness suite with hostile files and fake tools (M3 step 6) |

### Storage (§8)

| ID | Requirement | MS | Acceptance | Status |
| --- | --- | --- | --- | --- |
| STO-01.1 | File system: confined paths, RO/RW, safe names, temp path, fsync/atomic rename, copy+verify | M0–M1 | contract tests | In Progress: read-only confinement verified; write path M1 |
| STO-01.2 | Free space, permissions, volume ID, mount/offline status | M1 | | Implemented (ADR 0027): identity marker, write probe, free space before import/export (not on Windows yet), offline/swapped root detection |
| STO-02 | S3 and compatible providers via AWS SDK for Rust | M4 | contract tests against local S3 | Implemented (read-only cataloging and managed S3 storage, ADR 0047, 0048; retry and fault tests; a real authorized bucket open) |
| STO-03 | Four storage modes, migration, replication, offline cache | M4 | | In Progress (transfers ADR 0049; offline copies, storage filter, measured usage ADR 0050; backups open) |

### Import (§9)

| ID | Requirement | MS | Status |
| --- | --- | --- | --- |
| IMP-01 | General import wizard (dry run, copy default, idempotent, resumable) | M1 | Done (local folders incl. mounted cards and OS-mounted devices, browser upload and drag and drop, ADR 0030; native MTP/PTP decided against for now, ADR 0053) |
| IMP-02 | Apple Photos via PhotoKit (macOS) and exported folders | M4 | In Progress (exported folders with XMP sidecars and Live Photos done, ADR 0052; PhotoKit open) |
| IMP-03 | Google Takeout (multi-part, safe extraction) and Picker API | M4 | In Progress (Takeout archives and extracted exports done, ADR 0051; Picker API open) |
| IMP-04 | Own manifests, other exports; optional Immich connector | M4/after beta | In Progress (own full exports done, ADR 0053; Immich connector after beta) |

### Identity, security, operations (§10)

| ID | Requirement | MS | Acceptance | Status |
| --- | --- | --- | --- | --- |
| IAM-01.1 | Local single user without account; OS user controls access | M0 | | Implemented (per-start access key, ADR 0006) |
| IAM-01.2 | Server accounts, revocable sessions, one-time admin onboarding | M5 | | Verified (ADR 0054; API, smoke and browser tests) |
| IAM-01.3 | Roles per library; enforcement on API, catalog and storage | M5 | IDOR/BOLA tests | Verified (ADR 0055; every library route as stranger, viewer and editor; foreign ids in bodies) |
| IAM-01.4 | Private/shared libraries, personal ratings, share links | M5 | | Verified (ADR 0055, 0056, 0057; API leak tests, E2E `19-accounts`, `20-share-links`) |
| IAM-01.5 | Established auth libraries, password hashing, session rotation, CSRF, rate limits, OIDC | M5 | | In Progress: Argon2id, rotation, CSRF guards, limits per address and account (ADR 0054), requests per client address (ADR 0071); OIDC later by owner decision |
| IAM-01.6 | Cloud: strict tenant scoping | M6 | cross-tenant tests | Verified: a database, role and application per tenant, routing by host, one-time setup link (ADR 0064); `apps/server/tests/cloud.rs` checks every protected route, sessions, setup tokens, share links, folders and database access across tenants, eight tenants at once, and the Compose smoke across two tenants through Caddy; quotas with provided storage (ADR 0066) |
| SEC-01.1 | Loopback-only local server, random/controlled port, short-lived bootstrap, Host/Origin/CSRF checks, CORS deny-by-default | M0 | API and smoke tests | Verified |
| SEC-01.2 | Tauri least privilege, restrictive CSP, no external pages in the privileged WebView, native dialogs | M0 | | Implemented (Linux; manual check) |
| SEC-01.3 | Untrusted media: limits on dimensions, bytes, time, memory; isolated workers; no active SVG/HTML | M0–M2 | | In Progress: subprocess isolation, timeouts, pixel/byte limits, untrusted libvips loaders blocked (ADR 0019); per-process memory caps and sandboxing planned |
| SEC-01.4 | Log redaction, default offline, documented outbound connections, no telemetry | M0 | | Implemented |
| SEC-01.5 | Security/privacy docs, threat model, dependency audits, SBOM, license notices; critical vulns block release | M0–M7 | CI | Implemented: threat model (T-01 to T-51), cargo-deny and npm audit in CI, SBOM and notices for every artefact (ADR 0070), security review M7 (`docs/security/review-m7.md`); release blocker check in step 7 |
| OPS-01.1 | Guided backup of catalog and configuration; restore on another machine | M5 | | Verified: guided backup with manifest, offline restore into a new installation, credentials kept apart (ADR 0061) |
| OPS-01.2 | Verified restore tests, documented backup responsibilities | M5 | | Verified: restore test with hashes and row counts, `docs/operations/backup.md` (ADR 0061) |
| OPS-01.3 | Reconciliation and integrity report, safe repair suggestions, never delete unknown files | M1 | | Implemented: read-only integrity job and report (ADR 0029) |

### Interfaces (§4)

| ID | Requirement | MS | Status |
| --- | --- | --- | --- |
| API-01 | REST/JSON with OpenAPI as primary interface; binary data via HTTP | M0 | Verified (drift tests in Rust and web) |
| API-02 | Job progress and catalog changes via SSE or WebSocket | M1 | Verified: jobs, media, albums and library settings/members as SSE per library, checked per event against session and membership (ADR 0060) |
| API-03 | Narrow desktop IPC for native dialogs and bootstrap only | M0 | Implemented (`select_folder`) |
| API-04 | Server/client API compatibility negotiation | M5 | Verified (ADR 0059) |

### UX (§11)

| ID | Requirement | MS | Status |
| --- | --- | --- | --- |
| UX-01 | One SPA for desktop and browser | M0 | Verified (Chromium E2E, desktop manual) |
| UX-02 | Own design system, wireframes in `docs/design`, own icon | M0 | Implemented ([design-concept.md](../design/design-concept.md)) |
| UX-03 | First start: local, choose folder or create library, scan, images during scan, skippable | M0 | Implemented (browser-verified) |
| UX-04 | Accessibility: keyboard, focus, ARIA, contrast, no colour-only states, accessible dialogs | M0+ | In Progress: no screen-reader or contrast audit yet |
| UX-05 | English and German (CH) with i18n from day one | M0 | Verified (completeness test) |
| UX-06 | Configurability with reset and safe fallback (theme, thumbnail size, panels, shortcuts, scaling) | M0–M2 | In Progress: theme, language, size, details panel, reset |
| UX-07 | Clear empty states, progress and cancel for long jobs, per-item errors, no false success | M0 | Implemented |
| UX-08 | Responsive browser view, mobile core flows | M6 | Verified: phone and tablet layouts, touch gestures, 40 px targets (ADR 0062, E2E `24-responsive`); editor and map on phones open |

### Performance and quality (§12)

| ID | Requirement | MS | Status |
| --- | --- | --- | --- |
| PERF-01 | 100k catalog test; 1M synthetic records scaling test | M1 | Verified: 100'000 real files scanned in 106 s, rescan 8.4 s, 43 MiB peak (`tests/benchmarks/real-files.mjs`); 1M synthetic records (`timeline_bench`); see poc-results |
| PERF-02 | Warm start < 2 s to usable library (documented hardware) | M1 | Verified on the reference laptop: 19–24 ms to the first timeline page with 100'000 media (41–51 ms under load); desktop window start not measured separately |
| PERF-03 | Search p95 < 200 ms on 100k | M1 | Verified: text search p95 36–124 ms over HTTP on 100'000 real files, filters ≤ 67 ms; under heavy machine load a term that matches every medium reached 279 ms (poc-results) |
| PERF-04 | 60 FPS scrolling with cached thumbnails | M1 | Verified in headless Chromium: 100k grid with real cached thumbnails, p95 frame 16.7–16.8 ms, no frame over 25 ms (`tests/benchmarks/scroll.mjs`); a reference device with GPU and the desktop WebViews open |
| PERF-05 | Configurable cache and worker limits, cancellation, backpressure, metrics | M1 | Implemented (ADR 0025): worker and cache options, LRU budget, metrics; memory peak on Linux only |
| QA-01 | Originals never changed: hashes before/after | M0+ | Verified |
| QA-02 | CI: fmt, clippy, tests, frontend checks, dependency audit, build, API drift, migrations | M0 | Verified (GitHub Actions) |
| QA-03 | Storage contract tests (FS now, S3 M4) | M0–M4 | In Progress (FS and S3 contracts against an in-process S3 server with fault injection, ADR 0047; a run against a real bucket open) |
| QA-04 | Web and desktop E2E with reproducible media | M1 | Implemented: web suite with Playwright (`tests/e2e`, ADR 0019) and desktop smoke test over WebDriver (`tests/desktop`), both in CI |
| QA-05 | Native smoke tests Windows/macOS/Linux, Arch Linux | M0–M7 | Implemented: core tests on every platform in CI; every installed artefact checks itself on its platform (`release.yml`, `--self-test`, ADR 0069); with media tools on Arch and Ubuntu |
| QA-06 | Fuzzing of untrusted parsers and path handling | M1/M2 | Implemented: property tests with `proptest` in every `cargo test` run (ADR 0041); coverage-guided fuzzing open |

### Licensing, packaging, documentation (§2, §4, §14)

| ID | Requirement | MS | Status |
| --- | --- | --- | --- |
| LEG-01 | License inventory incl. native libraries and codecs; no product license without approval | M0 | Implemented ([license-inventory.md](../legal/license-inventory.md); product license AGPL-3.0-only approved by the owner, ADR 0032) |
| LEG-02 | Distributable native tool builds (LGPL configuration, notices, source offers); codec patent questions | M7 | Done: LGPL builds without HEVC for Windows (ADR 0073) and macOS (ADR 0074), notices, sources with the release |
| PKG-01 | Installers: Windows MSI/EXE, macOS DMG, Linux AppImage/Arch package; signing only with authorized certificates | M7 | Implemented, unsigned (ADR 0069): MSI, universal DMG, Arch package, .deb (x86_64, ARM64), built and installed in CI; AppImage and bundled tools for Windows and macOS not in the beta; signing blocked without certificates |
| PKG-02 | Server binary, OCI image and Compose, update/backup guide | M5 | Planned |
| DOC-01 | README, development program, traceability, architecture, ADRs, threat model, design | M0 | Implemented |
| DOC-02 | User manual DE/EN, test report, release notes | M7 | Implemented: user manual DE/EN (`docs/manual`), capability matrix, test report and release notes for 0.1.0-beta.1 (M7) |

## Toolchain and dependency changes

| Date | Change | Reason |
| --- | --- | --- |
| 2026-12-17 | Rust 1.97.0 → 1.100.1 (`rust-toolchain.toml`) | match the tested local Arch toolchain; CI installs the pin |
| 2026-12-17 | `jiff` 1.1.1 added | local time zone offset at a given instant (ADR 0005) |
| 2026-12-17 | `dunce` 1.0.5 as direct dependency (was transitive) | canonical paths without the Windows `\\?\` prefix in storage, catalog and server |
| 2026-12-17 | `imagesize` 0.15.0 (MIT; features jpeg, png, gif) | image dimensions in process instead of one `vipsheader` process per file |
| 2026-12-18 | `quick-xml` 0.42.0 as direct dependency of `imgstow-metadata` (MIT; already in the tree via `plist`) | XMP packets and sidecars (ADR 0021) |
| 2026-12-19 | `proptest` 1.12.0 (MIT OR Apache-2.0, default features off) as dev-dependency of domain, metadata and application | property tests of untrusted parsers (QA-06, ADR 0041); approved by the owner |
| 2026-12-17 | GitHub Actions: checkout v7.0.1, setup-node v7.2.0, rust-cache v2.9.3, cargo-deny-action v2.1.5 (SHA-pinned) | CI (QA-02) |
