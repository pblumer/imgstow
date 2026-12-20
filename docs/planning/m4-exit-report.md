# M4 exit report (Storage & Import)

Date: 2026-12-20. The gate from the specification (§15 M4) reads:
> "End-to-end S3 contract + optionally a real authorized bucket; retry/crash/SHA/migration, Takeout fixtures, Apple export fixtures and macOS PhotoKit test; real OAuth integration as far as authorized, otherwise the limitation stated clearly."

Scope:
- S3 and S3-compatible storage, read-only and managed;
- transfers between storage;
- offline copies;
- Google Takeout, Apple Photos exports and imgstow's own exports;
- the device decision.

Evidence keys (L, CI, E2) are defined in [traceability.md](traceability.md).

**Result: the gate is met on Linux, with the limitations the gate allows stated below.**
- Every criterion that can be tested without third-party accounts has an automated test that runs locally (Arch Linux, `IMGSTOW_REQUIRE_MEDIA_TOOLS=1`) and in CI.
- The owner decided not to use a real AWS bucket for now (2026-12-20). S3 is verified against an S3 server in the test process (`s3s-fs`).
- PhotoKit and OAuth (Google Picker) are not built in M4, by owner decision. The gate's "otherwise the limitation stated clearly" applies to them.

## Criteria

| Criterion | Evidence | Result |
| --- | --- | --- |
| End-to-end S3 contract | Contract tests `crates/storage-s3/tests/contract.rs` and `managed.rs`:<br>• access before credentials are kept<br>• paged listing with filters and sidecars<br>• hashed and cached downloads<br>• cache budget<br>• sidecars and exports<br>• stopped service<br>• managed marker<br>• publish without replacing<br>• multipart uploads<br>• checked deletes<br>Endpoint policy against SSRF (`endpoint.rs`); private credentials (`secrets.rs`).<br>Integration: `a_bucket_prefix_is_cataloged_read_only`, `imports_go_into_managed_s3_storage`, `copies_to_s3_keep_the_asset_and_its_sidecar`, `pinned_media_stay_readable_without_their_bucket`.<br>Browser E2E `16-s3.spec.ts` (8 steps, HTTP through the server against the test S3 server) | Met (test server); a real bucket is not used, by decision |
| Retry | **New:** the test server injects `503 SlowDown` faults.<br>• `busy_services_are_retried_and_lasting_faults_are_unavailable`: two refusals of a download and of a listing page are retried (three attempts); a lasting fault is *unavailable*, never *missing*, and leaves nothing half-written in the cache; the service coming back works again.<br>• `an_import_stopped_by_a_failing_bucket_continues_without_duplicates`: a single refused upload is retried within the copy; while the bucket refuses writes, an import does not start; a fault in the middle of a copy stops it, keeps what was committed, and continuing later finishes without a second copy | Met |
| Crash | Import journal in every state (`copy_recovers_from_a_crash_in_every_journal_state`, `a_plan_interrupted_by_a_crash_is_dropped`); transfers (`an_interrupted_transfer_continues_without_duplicates`).<br>**New:** `extraction_folders_do_not_outlive_their_imports`: a Takeout plan cut off by a crash is dropped with its extracted archives at the next start; leftover folders are swept; a planned import keeps its extraction and still copies | Met |
| SHA | Every copy (import, transfer, offline copy, upload to S3) is checked against the SHA-256 read from the source before it is published. Downloads are hashed on the way. Full exports are checked against their manifest per original (`a_full_export_is_imported_with_its_organisation`, a planted file refused) | Met |
| Migration | Between storage: copy and move between folders and buckets, with only matching managed sources deleted (`moves_delete_only_managed_sources_that_still_match`).<br>Of a library to another catalog or machine: full export import (ADR 0053).<br>Of the catalog schema: migrations 0027 to 0032 applied once on open (`reopening_applies_migrations_once_and_db_is_consistent`, every test opens a migrated catalog) | Met |
| Takeout fixtures | Generated two-part ZIP and TGZ archives:<br>• zip slip, zip bomb, links, budget and repeats across parts (`imgstow-takeout` unit tests);<br>• sidecar naming rules and ambiguity;<br>• property tests (`crates/takeout/tests/properties.rs`).<br>`takeout_archives_are_imported_with_their_sidecars`; browser E2E `17-takeout.spec.ts` | Met (generated fixtures; no real export of a Google account is in the repository, as it would hold personal data) |
| Apple export fixtures | `apple_exports_keep_their_sidecars_and_live_photos` (XMP as Photos writes it: time, place, title, keywords; a Live Photo filed apart by its times stays paired; `.AAE` left out); `apple_photos_time_and_place`; property tests of XMP dates and positions; browser E2E `18-apple-export.spec.ts` | Met (fixtures built from Apple's documented XMP fields) |
| macOS PhotoKit test | Not built: PhotoKit needs a native macOS app with the user's permission (ADR 0052) | **Limitation stated** (owner decision: export folders now, PhotoKit later) |
| Real OAuth integration | Google Picker API not built; Takeout covers the full migration (ADR 0051) | **Limitation stated** (owner decision: Takeout now, Picker later) |

At the gate, all tests are green locally and in CI:
- Rust: 333 tests (L1);
- web unit tests: 86;
- browser E2E: 87 steps (E2).

## Scope delivered

| Spec item | Where | ADR |
| --- | --- | --- |
| S3 and compatible providers, read-only | AWS SDK for Rust with rustls/ring; key in a protected file, never in API, logs or exports; SSRF policy; bounded originals cache | 0047 |
| Managed S3 storage | Imports into a bucket or folder with an identity marker, multipart uploads, sidecar objects | 0048 |
| Transfers (migration, replication) | Copy or move between folders and buckets through a journal; moves delete only matching managed sources | 0049 |
| Offline copies, storage filter, usage | Pins of media and albums, offline store by SHA-256, reads fall back to it; timeline storage filter; requests and bytes per bucket | 0050 |
| Google Takeout | Multi-part ZIP/TGZ, safe staged extraction, JSON sidecars, trash, favourites, albums | 0051 |
| Apple Photos exports | XMP sidecars along with every import, time and place from sidecars, Live Photos kept together | 0052 |
| Own exports, devices | Full exports as import source with manifest check and their organisation applied; MTP/PTP through the OS mount | 0053 |

## Found and fixed during M4

- **Copies from S3 into a managed folder failed.** The folder provider could not stage a file from another kind of storage (step 4; `stage_file`).
- **Live Photo halves could be filed into different month folders by an import**, where they no longer paired. The video now follows its photo (step 6).
- **Sidecars of imported files were left behind**, and with them the times and places Apple Photos had changed (step 6).
- **Archive placement used hard links**, which some file systems lack. It is now a checked rename (step 5).
- **A test assumed `exiftool`**, which the CI runners do not have (step 5). Integration tests now require only the libvips tools.

## Deviations and open items (not blocking the gate)

- **Real buckets:**
  - No AWS, MinIO, Backblaze or Wasabi bucket was used. Providers' differences (multipart limits, checksum headers, eventual consistency) are covered only by the SDK and the S3 server in the test process.
  - Before beta, a run against at least one authorized real bucket is recommended (QA-03 remains in progress).
- **PhotoKit (IMP-02) and the Google Picker API (IMP-03)** are open, as are the Immich connector and other migrations (IMP-04, after beta).
- **Credentials:** short-lived credentials (STS, SSO) and the OS keychain are open (T-29 to T-32 residual). Incomplete multipart uploads are left to a bucket lifecycle rule.
- **Offline store:** not encrypted at rest (as the catalog and caches). The grid has no offline symbol yet. Usage counters are not persisted across restarts.
- **Takeout:**
  - The time zone of `photoTakenTime` is not in the export, so the wall clock follows the system's zone.
  - Shared albums, people, Google's own edits and the archive state are not taken over.
  - The extracted copy needs about as much free space as the archives.
- **Native MTP/PTP** is decided against for now (ADR 0053). A proof of concept may follow after beta.
- **macOS/Windows:**
  - CI runners there have no media tools, so the import criteria with real media are verified on Linux only (same deviation as at M0 to M3).
  - The S3 contract and the `imgstow-takeout` tests run on all three systems.
- **From earlier milestones, still open:** RAW unverified (licensed samples needed), CAT-07 network mounts and the NAS test, installers and bundled media tools (M7), decoder sandboxing.
