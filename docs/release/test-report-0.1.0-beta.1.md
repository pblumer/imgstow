# Test report: imgstow 0.1.0-beta.1

Date: 2026-12-22. Source: `main` after M7 step 6 (`7ee9dae`), plus this report's change. The tag builds the same tree again in CI before anything is published.

This report closes the release checklist item "Test report" (`docs/release/checklist.md`). It sums up what was tested and links to where the details are: the exit reports of M1 to M6, `poc-results.md`, `traceability.md` and the security review.

## Platform matrix

Every pull request runs these jobs in CI (`.github/workflows/ci.yml`); all passed on the last change of M7 step 6.

| Platform | What runs |
| --- | --- |
| Arch Linux (container) | `cargo fmt`, `clippy -D warnings`, every Rust test with the media tools required, desktop build |
| Windows Server 2025 | Rust tests without media tools, including the Windows-only junction test |
| macOS 15 | Rust tests without media tools |
| Ubuntu 24.04, Chromium | Playwright E2E against the real server, on SQLite and on PostgreSQL |
| Ubuntu 24.04, WebKitGTK | Desktop E2E: the Tauri app driven by WebKitWebDriver |
| Docker x86_64 and arm64 | Server image built and smoke-tested |
| All targets | Third-party notices and SBOM (`scripts/notices.mjs`) |
| — | `cargo-deny` (licences, advisories, sources); `npm audit`; one version everywhere |

Every packaging change, and the tag, runs `.github/workflows/release.yml`. Each artefact is installed or unpacked there and checked with the self-test.

| Artefact | Installed and self-tested on | Media tools found |
| --- | --- | --- |
| Arch package (x86_64) | Arch Linux container | ✓ libvips, FFmpeg |
| .deb (x86_64, arm64) | Ubuntu 24.04 | ✓ libvips, FFmpeg |
| MSI (x86_64) | Windows Server 2025 | Reported as missing, as expected (installed by the user) |
| DMG (universal: x86_64 and arm64) | macOS 15; code signature checked for both architectures | Reported as missing, as expected |
| Server archive (x86_64, arm64) | Ubuntu 24.04 | — (server smoke test) |
| Server image (x86_64, arm64) | Docker | ✓ in the image |

Not tested: real Windows 10/11 or macOS desktops with winget and Homebrew tools installed, Linux distributions other than Arch and Ubuntu, and phones (only the browser's responsive layout, E2E 24).

## Results

| Suite | Result |
| --- | --- |
| Rust, whole workspace, media tools required (SQLite) | 419 passed, 0 failed; 1 ignored (a timing benchmark that runs in release) |
| Rust catalog, API, integration and server tests on PostgreSQL | 197 passed, 0 failed |
| Web unit tests (Vitest) | 99 passed; typecheck and lint clean |
| Playwright E2E (25 specs) | 114 passed on SQLite, 114 passed on PostgreSQL |
| Walk-through of every screen in English and German | Passed: no message key, no English left in German, no control without a name (`25-walkthrough.spec.ts`) |
| Desktop E2E (Tauri, WebKitGTK) | Passed in CI |
| Exit scenario: a library leaves and arrives in a new installation | Passed on SQLite and PostgreSQL (`apps/server/tests/smoke.rs`) |
| `npm audit` (web, E2E) | 0 vulnerabilities |
| `cargo-deny` | Passed in CI |

## Benchmarks

Measured in M1 with 100'000 real JPEG files (details and machine in the [M1 exit report](../planning/m1-exit-report.md) and [poc-results.md](../planning/poc-results.md)):

| Requirement | Target | Measured |
| --- | --- | --- |
| First scan of 100'000 files | — | 106 s (945 files/s, 0 errors) |
| Start to the first timeline page (PERF-02) | < 2 s | 19–24 ms (41–51 ms under heavy load) |
| Search on 100'000 media (PERF-03) | p95 < 200 ms | 36–124 ms over HTTP. Under heavy load, a term matching every medium took 279 ms; selective terms stayed below the target |
| Scrolling with cached thumbnails (PERF-04) | 60 FPS | p95 frame 16.7–16.8 ms, no frame over 25 ms |

The settings show live figures (thumbnail times, scan per file, cache hits) under **Performance**. M2 to M6 changed no hot path without measuring again; see their exit reports.

## Data integrity

- **Originals are never written.** Every E2E spec that touches files compares checksums and modification times of the media and the memory card before and after.
- **Imports and transfers** verify every copy by SHA-256 before it enters the catalog (`tests/integration/tests/import.rs`, `transfer.rs`).
- **Exports:**
  - A full export copies every original and checks it against the manifest.
  - The exit scenario checks the export without imgstow.
  - It then removes the old installation and takes everything into a new one, edits included.
- **Backups:**
  - A backup is checked by size, SHA-256, `PRAGMA integrity_check` and the row count of each table, both when it is made and when it is restored.
  - A changed snapshot is refused before anything is copied.
  - A restore never writes over a catalog.
  - The same steps run from the server and from the desktop app (`apps/desktop/tests/cli.rs`).
- **Concurrent changes:**
  - Two people changing one medium at the same moment: exactly one change wins and the other gets a conflict, nothing is lost (`crates/api/tests/together.rs`).
  - One's own quick changes are serialised (M7 step 1).
- **Library check:** compares the catalog with the disk and reports missing, changed and unknown files (E2E 07).

## Crash recovery

- **Import:** the journal recovers from a crash in every state (`copy_recovers_from_a_crash_in_every_journal_state`). A plan interrupted by a crash is dropped (`a_plan_interrupted_by_a_crash_is_dropped`).
- **Transfers** continue without duplicates (`an_interrupted_transfer_continues_without_duplicates`).
- **Exports:** an export interrupted by a crash is removed at the next start (`an_export_interrupted_by_a_crash_is_removed_at_start`).
- **Server killed:**
  - Changes confirmed to two people survive, on SQLite and on PostgreSQL (`confirmed_changes_survive_a_crash_with_two_people`, `…_on_postgres`).
  - Edits and their history survive a restart (`edits_and_their_history_survive_a_restart`).
- **Media tools:** hanging tools are killed at their limit or on cancel, and crashing tools fail with a short reason (`crates/media/tests/robustness.rs`).
- **Not tested:** a power cut on real hardware. SQLite's WAL mode with `synchronous=NORMAL` can lose the last commits but does not corrupt the catalog (M5 exit report).

## Storage and import contracts

- **File system** (`crates/storage/tests/filesystem.rs`): files are read only inside their root, with no escape through links or Windows junctions. A swapped or missing root is detected. Only managed folders take new files, and only the cataloged file is deleted there.
- **S3** (`crates/storage-s3/tests/contract.rs`, `managed.rs`): against a local S3-compatible test server, on Linux, Windows and macOS. Covered:
  - credentials are kept by the machine that reads;
  - paged listing, hashing, ranges and retries;
  - managed storage only in an empty bucket or folder;
  - no other bucket is touched.
- **Not tested:** a real, authorized cloud bucket (no paid resources without the owner's approval).
- **Imports with fixtures:**
  - Google Takeout: archives in several parts and extracted folders (`takeout.rs`).
  - Apple Photos exports with XMP sidecars and Live Photos (`apple_export.rs`).
  - imgstow full exports (`apply_export.rs`).
  - E2E 17 and 18 run the Takeout and Apple imports.
- **Not tested:** imports from a real Apple Photos library (PhotoKit) or the Google Photos Picker; neither is offered.

## Security and licence inventory

- The [security review of M7](../security/review-m7.md) lists the findings, the new surfaces and the known residual risks. Each risk is in the release notes.
- It was checked again for this report. The changes since then are:
  - the desktop app's `--check-backup` and `--restore`: they read a local folder and write only into an empty data folder, with no network;
  - translated error messages: they show the server's message as before;
  - the fixes of the walk-through.

  None adds a new trust boundary. No GitHub issue is open.
- **Licences:**
  - `THIRD-PARTY-NOTICES.txt` and a CycloneDX SBOM come with every artefact (ADR 0070).
  - `cargo-deny` checks licences and sources on every change.
  - The [licence inventory](../legal/license-inventory.md) covers the media tools, which are not bundled.

## Blockers and deviations

Nothing blocks the beta. Two items are blocked by decision, with the reason recorded on the checklist:
- **Signing and notarization:** there are no certificates, and signing needs the owner's separate approval. The release notes say how to verify the downloads.
- **Bundled media tools:** decided by the owner for after the beta (LEG-02). Windows and macOS users install them with winget or Homebrew.

Known limits are listed in the [release notes](notes-0.1.0-beta.1.md) and the user manual's chapter "Limits of this beta".
