# Threat model

Status: M0 (2026-12-17). Scope: desktop app and headless server on one machine,
loopback only, read-only referenced folders. Multi-user, remote access, S3 and cloud
are out of scope until M4–M6 and get their own sections then. Method: data flow +
STRIDE per trust boundary; every threat lists the control in code and its evidence.

## Assets to protect

1. **Originals** (photos/videos of the user): integrity first (never modified or
   deleted), confidentiality second.
2. **Private metadata**: GPS positions, capture times, camera data, file paths.
3. **Catalog** (`catalog.sqlite3`): integrity and availability; it is rebuildable from
   the originals only partially (future albums/ratings/edits are not).
4. **Access key and session IDs**: grant full API access. **S3 keys** (M4): grant
   access to the user's buckets.
5. **The user's machine**: no code execution or file access beyond the chosen folders.

## Trust boundaries and data flows

```mermaid
flowchart LR
    subgraph untrusted [Untrusted]
        web["Other web pages<br/>in the user's browser"]
        lan["Network / LAN"]
        s3["S3 services<br/>(user-supplied endpoint)"]
        files["Media files and<br/>their metadata"]
        proc["Other local processes<br/>(same or other user)"]
    end
    subgraph imgstow [imgstow process]
        api["HTTP API<br/>127.0.0.1"]
        core["Core: scan, catalog"]
        ui["SPA in WebView / browser"]
    end
    tools["Decoder subprocesses<br/>(vips, ffmpeg, ffprobe)"]
    data[("Data directory")]
    origin[("Referenced folders")]

    web -. "B1: cross-origin requests,<br/>DNS rebinding" .-> api
    lan -. "B2: blocked by loopback bind" .-> api
    proc -. "B3: loopback port reachable" .-> api
    ui -->|"session cookie"| api
    api --> core
    core -->|"B4: read-only, confined"| origin
    files --> origin
    core -->|"B5: argument list, timeout"| tools
    tools -->|"output"| core
    core --> data
    core -->|"B6: endpoint policy, key, SHA-256"| s3
```

## Threats and controls

| ID | Boundary | STRIDE | Threat | Control (code) | Evidence | Status |
| --- | --- | --- | --- | --- | --- | --- |
| T-01 | B2 | I, T | API reachable from the LAN | Host refuses non-loopback bind addresses (`apps/server` `start`), desktop binds `127.0.0.1:0` | `apps/server/tests/smoke.rs` (0.0.0.0 refused) | Mitigated |
| T-02 | B1 | S, T | Malicious page sends state-changing requests to the API (CSRF) | `SameSite=Strict` cookie; `X-Imgstow-Request: 1` (forces a preflight that is never answered, no CORS layer); Origin allow-list | `crates/api/tests/http.rs` (missing header/origin → 403) | Mitigated |
| T-03 | B1 | I | DNS rebinding: attacker domain resolves to 127.0.0.1 and reads responses | Host header allow-list on every request (421) | `crates/api/tests/http.rs` | Mitigated |
| T-04 | B1 | I, T | Another site on `127.0.0.1:<other port>` is same-site; cookies are not port-isolated | Custom header + Origin check on mutations; `Cross-Origin-Resource-Policy: same-origin` and no CORS on reads; COOP | `crates/api/tests/http.rs` (headers) | Mitigated, residual: a local site can still make *simple* GET requests that it cannot read |
| T-05 | B3 | S, I | Other local process (or user) calls the API | 256-bit access key exchanged for a session; constant-time comparison; 10 failures/min → 429 | `crates/api/src/security.rs` tests | Mitigated; a process running as the same OS user can read the desktop key from memory — out of scope (same trust as the user) |
| T-06 | B1 | I | Access key leaks via URL, logs or referrer | Key in URL fragment (`#key=`), removed from the address bar after sign-in; never logged; `Referrer-Policy: no-referrer`; server prints the link to stdout only; `IMGSTOW_ACCESS_KEY` via environment, not argv | Browser E2E (2026-12-17), log review | Mitigated |
| T-07 | UI | T, E | Script injection into the UI (e.g. through file names or EXIF strings) | Svelte escapes text; no `{@html}`; CSP `script-src 'self'`, `object-src 'none'`, `base-uri 'none'`; `nosniff` | `npm run lint`, CSP check in browser E2E | Mitigated |
| T-08 | UI | I | Session theft via script | Cookie `HttpOnly`; no tokens in `localStorage` | Browser E2E (cookie not readable by JS) | Mitigated |
| T-09 | UI | T | Clickjacking | `frame-ancestors 'none'`, `X-Frame-Options: DENY` | `crates/api/tests/http.rs` | Mitigated |
| T-10 | B4 | T | Original modified or deleted by imgstow | Below referenced (read-only) roots the adapter only reads; writes only below managed roots (`read_write`), refused elsewhere (`Forbidden`); no delete path for originals (only the adapter's own staging files); new files never replace an existing one (hard link or checked rename); import sources are only read; scan never deletes; missing only after a complete walk of a reachable, non-empty root | `tests/integration/tests/scan.rs`, `media_slice.rs`, `import.rs` (source bytes and mtime unchanged, names never replaced, writes below a referenced root refused) | Mitigated |
| T-11 | B4 | I, E | Path traversal / symlink escape out of a referenced folder | `RelativeMediaPath` rejects `..`, absolute, NUL; canonical confinement on every access; walk does not follow links; API never accepts file paths except when adding a folder | `crates/storage/tests/filesystem.rs`, `crates/domain` tests, API path tests | Mitigated (Unix verified; Windows symlink/junction tests open) |
| T-12 | API | I, E | Adding an arbitrary folder through the server API (e.g. `/etc`, `~/.ssh`) | Server: folder must lie below a `--media-root` allow-list; desktop: native dialog chosen by the user | `apps/server/tests/smoke.rs` (policy 403) | Mitigated |
| T-13 | API | I | UI files outside `dist/` served | rust-embed serves embedded files only; requests with `..`, `.`, `\`, `%` refused | `crates/api/tests/http.rs` | Mitigated |
| T-14 | B5 | E, D | Malicious media exploits a decoder | Decoders run as subprocesses (crash isolation), argument lists only, `file:` prefix for FFmpeg, null stdin, timeout and kill, bounded output; EXIF parsed by a memory-safe crate | `crates/metadata`, `crates/media` tests with broken fixtures | Partially mitigated: subprocesses run with the user's privileges (no sandbox yet) |
| T-15 | B5 | T | File names interpreted as options (`-x.jpg`, `name[opts]`) | Absolute paths; `file:` for FFmpeg; neutral symlink for names with `[` | Tests with bracket names | Mitigated |
| T-16 | B5 | D, E | Decompression bomb / huge image exhausts memory or CPU; a file with a harmless name reaches a risky decoder | Size read from the header before decoding; images above 250 MP or 2 GiB refused; FFmpeg `-max_pixels`; FFmpeg/ffprobe open videos through the `file:` protocol only and with the demuxers of the cataloged containers only (no playlists, concat lists or disguised images, ADR 0046); libvips untrusted loaders (ImageMagick, SVG, JPEG 2000, …) blocked for all non-RAW formats; two decoder threads; subprocess with timeout; shrink-only thumbnails; bounded concurrency | `decompression_bombs_and_huge_files_are_refused_before_decoding`, `untrusted_loaders_are_not_used_for_disguised_files`, `decoders_run_with_untrusted_loaders_blocked_except_for_raw`, `refuses_oversized_files_and_rasters`, `every_ffmpeg_run_is_limited`, `hostile_files_fail_cleanly`, `names_are_never_options_or_urls`, `a_library_of_hostile_files_fails_cleanly` | Mitigated; residual: no per-process memory cap yet; RAW decoding uses LibRaw, which libvips itself marks untrusted (subprocess, timeout) |
| T-17 | API | D | Large request bodies or request floods | 64 KiB JSON limit; scan per root at most once; paging limits | `crates/api/tests/http.rs` | Partially mitigated: no general rate limit (loopback only) |
| T-18 | Data | T | Catalog corruption on a network share | Data directory on a network FS refused (Linux mount table; Windows UNC paths) | `crates/catalog` fsguard tests | Partially mitigated: macOS mounts and mapped Windows drives not detected |
| T-19 | Data | T | Two processes write the same catalog (and one "recovers" the other's running jobs) | Exclusive OS lock on `imgstow.lock`, taken before recovery; released by the OS on crash | `a_data_directory_is_used_by_one_catalog_at_a_time`, `a_second_server_on_the_same_data_directory_is_refused` | Mitigated |
| T-20 | Data | I | Catalog or thumbnails readable by other OS users | New data directories created `0700`; desktop app data dir set to `0700`; warning for an existing accessible server data dir | `a_new_data_directory_is_private_to_the_user` | Mitigated on Unix; Windows relies on the per-user profile ACLs |
| T-21 | Logs | I | Paths, GPS or keys in logs | No keys or cookies logged; errors with internal details only in local logs; no telemetry | Code review | Partially mitigated: file paths appear in local logs (local only) |
| T-22 | Desktop | E | WebView navigates to a foreign site that then uses IPC | Navigation limited to the API origin; capability grants `select_folder` only to `http://127.0.0.1:*`; no shell/fs/http plugins | `apps/desktop/capabilities/main.json` | Mitigated; residual: any page on another loopback port could call `select_folder` if it were loaded in the window (navigation prevents this) |
| T-23 | Supply chain | T | Compromised or vulnerable dependency | Exact versions and lock files; `cargo-deny` (advisories, sources, licenses) and `npm audit` in CI; actions pinned by SHA | `.github/workflows/ci.yml` | Mitigated for known advisories |
| T-24 | B1 | I, D | Event stream (`/events`, SSE) keeps delivering after sign-out, is read cross-site, or keeps a graceful shutdown waiting | Session required to open; session re-checked before every event (sign-out or idle timeout ends the stream); same CORS/CORP rules as other reads (no CORS layer, so cross-origin `EventSource` cannot read it); `Cache-Control: no-store`; streams end on shutdown; events carry only job state of the requested library | `job_progress_is_streamed_as_server_sent_events` | Mitigated; open streams per session are not limited (local, authenticated clients only) |
| T-25 | B4 | T, I | Import writes outside its managed folder, or a crash leaves half-written files visible | Target paths are `RelativeMediaPath`s; folders created below the root are re-canonicalized (no symlink on the way); staging in a hidden work area; a file appears in the library only after checksum verification of the bytes read and of the staged copy; per-file journal with recovery at start; the managed folder must be empty or new, must not overlap other roots, and lies within the server allow-list | `tests/integration/tests/import.rs` (crash in every journal state, collisions, refused targets) | Mitigated; residual: on file systems without hard links the no-replace check and rename are two steps (only imgstow writes there) |
| T-26 | B4 | T, I | Export writes outside its folder, into a library folder, over existing files, or leaves half-written exports; exported CSV runs formulas; file names or tags break the XML of sidecars | Target must exist, lie within the server allow-list and outside every library folder; a new `.partial` folder is created (never an existing one) and renamed without replacing; every file is a validated relative path created new below it (re-canonicalized folders, no symbolic links on the way); removal only of folders named like a partial export; CSV cells starting with `= + - @` are prefixed with `'`; XML escaping of every value | `tests/integration/tests/export.rs`, `export.rs` unit tests, xmllint and exiftool check in the browser test | Mitigated; residual: exports contain absolute paths and GPS coordinates, and a full export a copy of every photo; they are written where the user chooses and are as private as that folder |
| T-27 | B3 | T, I, D | A crafted XMP packet, sidecar or IPTC block reads local files (XXE), exhausts memory, or makes the scan fail | In-process parser without DTD processing: declared entities are never expanded, only the five predefined ones and character references; packets, sidecars and IPTC blocks at most 1 MiB, nesting at most 64, values and keyword counts capped, control characters removed; container lengths are checked against the data; sidecars are read through the confined storage port and only next to a medium; a bad sidecar is a warning, never a scan failure | `descriptive.rs` unit tests (XXE, depth, size, bad UTF-8, truncated containers), `a_broken_or_oversized_sidecar_is_a_warning_not_a_failure` | Mitigated |
| T-28 | B4 | T, I, D | A crafted or tampered export, applied to a library, reads files outside its folder, exhausts memory, attaches marks to the wrong photos, or removes organisation | The folder must lie within the server allow-list; only four fixed file names are read from it, regular files only (no links), with size caps; the manifest's format, kind and version are checked and every other file must match its size and SHA-256; applying requires the previewed manifest checksum; media are matched only by content checksum, ambiguous matches are skipped; names go through the normal tag and album validation; changes use revisions (CAT-06); nothing is removed | `apply_export` unit tests, `an_export_is_applied_to_another_library_by_content` (tampered export, not an export, stale preview) | Mitigated; residual: a consistent forged export (manifest recomputed) can add tags and albums, as the user chose to apply it |
| T-29 | B6 | I, E | A user-supplied S3 endpoint reaches internal services (SSRF), for example the cloud metadata address, or a host name is rebound to such an address after the check | Endpoint policy (ADR 0047): `https://` except for this machine; link-local, unspecified, multicast and broadcast addresses never; private networks refusable with `--s3-public-endpoints-only`, plain HTTP only with `--s3-allow-http`; checked when a root is added and again on every DNS lookup by a filtering resolver; no redirects followed | `endpoint` unit tests, `s3_roots_over_http` (169.254.169.254 refused) | Mitigated |
| T-30 | B6 | I | S3 keys leak through the API, OpenAPI, logs, audit entries, catalog backups or exports, or are readable by other OS users | Key only in `<data>/secrets/s3-<root>.json` (folder 0700, file 0600, written atomically); never in a response, the catalog or the audit; request type marks it as a password and its debug output is redacted; the dialog clears the field after sending | `secrets` unit test, `s3::tests`, `s3_roots_over_http`, `a_bucket_prefix_is_cataloged_read_only` (catalog without the key), E2E 16 S3 | Mitigated; OS keychain for the desktop open |
| T-31 | B6 | T | A changed or swapped object is taken for the cataloged original (an ETag is not a content hash) | SHA-256 computed while downloading; cached copies reused only while size and ETag match; downloads conditional on that ETag (`If-Match`) | `downloads_are_hashed_cached_and_checked_for_changes` | Mitigated |
| T-32 | B6 | T | imgstow replaces or deletes objects in a bucket it does not own, or a crash leaves half-written or duplicate objects | Writes only below managed S3 roots (empty at set-up, identity marker, `Forbidden` elsewhere); uploads conditional (`If-None-Match: *`) with SHA-256 per request, multipart invisible until completed and aborted on failure; own uploads recognised by imgstow's SHA-256 in the metadata; deletes only after size and time match, conditional on the ETag (ADR 0048) | `crates/storage-s3/tests/managed.rs`, `imports_go_into_managed_s3_storage` | Mitigated; residual: services without conditional writes, leftover incomplete multipart uploads after a crash (bucket lifecycle rule recommended) |
| T-33 | B4, B6 | T | A move or migration loses originals: the source is deleted before the copy is safe, a changed source is deleted, referenced storage is changed, or a crash leaves a medium without any copy | Transfers (ADR 0049): copy checked against the cataloged SHA-256, published without replacing, committed as another location in one transaction with the journal; only then the source is deleted, only in managed storage and only while size and time match; referenced roots never; interrupted transfers recovered at start | `moves_delete_only_managed_sources_that_still_match`, `an_interrupted_transfer_continues_without_duplicates` | Mitigated; residual: replication is no backup (a purge removes all copies) |
| T-40 | B1, API | I | One member's personal stars and favourites become visible to others: in lists, filters, sidecars next to the files, exports, events or the audit log | Own marks only in `asset_marks`, read only with the acting account; sidecars, exports, events and audit use only the shared marks; a viewer's change publishes nothing (ADR 0056) | `stars_and_favourites_are_personal`, E2E `19-accounts.spec.ts` | Mitigated; residual: an editor's change also sets the shared marks, by design |
| T-39 | B1, API | I, T, E | One family member reads, changes or deletes another's library: ids of other libraries in paths or bodies (IDOR/BOLA), a new route without a check, a viewer that changes, an editor that purges or reconfigures storage | Members with roles per library; one rule per route in a middleware before every handler, failing closed, checked against the OpenAPI document; the library resolved from the path, other libraries answer 404 like missing ones; foreign ids in bodies refused or without effect; one library administrator always left (ADR 0055) | `crates/api/tests/access.rs`, `every_protected_operation_has_an_access_rule`, E2E `19-accounts.spec.ts` | Mitigated; residual: edit presets are shared by all accounts |
| T-38 | B1, API | S, I, E | Accounts of the family server: guessed or reused passwords, stolen catalog or backup used to sign in, a session that cannot be ended, a fresh server taken over before its owner, an account that manages others | Argon2id (RustCrypto, OWASP parameters), 10 to 256 characters; same reply and time for unknown accounts; session tokens of 256 bits stored only as SHA-256, `HttpOnly`/`SameSite=Strict`, rotated at sign-in, ended after 7 days idle and 30 days, by sign-out, by the user, on a password change and by administrators; 20 failures per address and 10 per account in their windows give 429; the first administrator only with the one-time setup token, once, in one transaction; account management for administrators only, one enabled administrator always left; account changes audited without secrets (ADR 0054) | `crates/api/tests/accounts.rs`, `apps/server/tests/smoke.rs`, browser E2E `19-accounts.spec.ts` | Mitigated; residual: an account can be locked for 15 minutes by anyone who knows its name; no second factor |
| T-37 | B4 | T | An export chosen as an import source brings in planted or changed files, or media the exporting user had trashed | The manifest and the organisation files are checked as in T-28; the plan reads the export again and requires the same manifest; an original is copied only when the manifest lists its path with the SHA-256 the plan computed; trashed media are left out; the organisation is applied only by content and only adding (ADR 0053) | `a_full_export_is_imported_with_its_organisation` | Mitigated; residual: a consistent forged export is imported as chosen |
| T-36 | B4 | T, I | A sidecar taken along with an import replaces another file's sidecar, is oversized or malformed, or moves a medium's time or place unnoticed | Sidecars are read through the storage port with the 1 MiB limit and must parse as XMP (no DTD); written as `<target name>.xmp` atomically, never over a different existing file; failures only warn; time and place from sidecars are shown with their source `xmp_sidecar` (ADR 0052) | `apple_exports_keep_their_sidecars_and_live_photos`, `apple_photos_time_and_place` | Mitigated |
| T-35 | B4 | T, D, I | A crafted Takeout archive writes outside its folder (zip slip, links), fills the disk or memory (zip bomb, lying headers, many entries), or attaches JSON data to the wrong media | Extraction (ADR 0051) only below a new folder imgstow owns: entry paths checked part by part (no absolute, `..`, drive letters, backslashes, control characters), links and devices never created, files created new and placed without replacing; per-file, ratio, entry and total-space limits with bytes counted while writing; only media and JSON below `Takeout/`; JSON read with a size cap and only known fields; sidecars matched by naming rules and decided by their title, ambiguous ones left out and counted; the folder removed when the import is over | `imgstow-takeout` unit and property tests (zip slip, zip bomb, budget, TGZ links), `takeout_archives_are_imported_with_their_sidecars` | Mitigated; residual: the extracted copy lies unencrypted in the data folder until the import is over |
| T-34 | B4 | I, T | Offline copies leak or deceive: full originals of pinned media lie in the data folder; a changed or partial file is shown as the original; unpinned copies stay behind | Offline store in the data folder with the catalog's protection, keyed and checked by the cataloged SHA-256, placed only after staging without replacing; rows recorded after the file; unpinned copies and stray files removed at the next sync (ADR 0050) | `pinned_media_stay_readable_without_their_bucket` | Mitigated; residual: not encrypted at rest (as catalog and caches) |

## Residual risks and planned work

- Decoder sandboxing (seccomp/landlock on Linux, App Sandbox on macOS, job objects on
  Windows) and explicit decode limits (pixels, bytes, duration): M1/M2.
- Network file system check on macOS and for mapped Windows drives (needs FFI or a
  safe wrapper crate; see CAT-07).
- Accounts, password hashing, session rotation, TLS, remote access: M5 (new threat
  model section for multi-user and IDOR/BOLA tests).
- S3 (T-29 to T-32): short-lived credentials and the OS keychain are open; cleanup of incomplete multipart uploads is left to a bucket lifecycle rule.
- Cloud tenant isolation: M6.

## Review

Update this document with every change to an interface, a trust boundary or a
security control. Next full review: end of M1.
