# M1 exit report (Library)

Date: 2026-12-18. Gate from the specification (§13 M1): "100k catalog test, existing
folder unchanged, idempotent re-import, offline drive safe, start/search benchmark,
E2E". Reference machine and methods: [poc-results.md](poc-results.md). Evidence keys
(L1, CI, E2, B1): [traceability.md](traceability.md).

**Result: the gate is met on Linux.** Every criterion has an automated test or a
recorded measurement. macOS and Windows run the core tests in CI but no E2E and no
benchmarks (same deviation as at M0).

## Criteria

| Criterion | Evidence | Result |
| --- | --- | --- |
| 100k catalog test | `tests/benchmarks/real-files.mjs`: 100'000 real JPEG files, first scan, second scan, memory (B1); `timeline_bench` with 100k and 1M synthetic records | First scan 106 s (945 files/s, 0 errors), second scan 8.4 s with 100'000 unchanged, 43 MiB peak memory. Timeline at 1M: see poc-results |
| Existing folder unchanged | `scan_is_idempotent_and_never_touches_originals` (bytes and modification times), E2E "originals are never changed" (01, 02), "files in the folder are never moved or changed" (03), the read-only memory card in 04; snapshot checks in every E2E spec | Passes in CI on every change |
| Idempotent re-import | `plan_then_copy_keeps_the_source_and_skips_duplicates` (second plan: all duplicates, nothing copied), `taken_names_are_renamed_never_replaced`, `copy_recovers_from_a_crash_in_every_journal_state`; E2E 04 (preview shows what is already there); rescans: second scan of 100k reports every file unchanged | Passes |
| Offline drive safe | `an_unreachable_folder_fails_the_scan_and_changes_nothing`, `an_empty_walk_never_marks_everything_missing`, `availability_follows_the_folder_and_detects_a_swapped_root`; E2E 06 "a folder that disappears is offline and comes back intact" | Passes; nothing is marked missing or removed while a folder is unreachable |
| Start benchmark (PERF-02, < 2 s) | B1, five warm restarts with 100'000 media | 19–24 ms to the first timeline page (41–51 ms under heavy machine load) |
| Search benchmark (PERF-03, p95 < 200 ms on 100k) | B1 over HTTP; `timeline_bench` search queries | 36–124 ms p95 over HTTP; under heavy load a term that matches every medium reached 279 ms, selective terms stayed below 100 ms |
| Scrolling (PERF-04, 60 FPS with cached thumbnails) | `tests/benchmarks/scroll.mjs`, 100k grid with real thumbnails | p95 frame 16.7–16.8 ms, no frame over 25 ms, all visible images loaded |
| E2E | `tests/e2e` (Playwright) in CI: first start, organize (incl. search), trash and duplicates, import, export, access and offline (E2) | 25 steps green locally and in CI |

## Found and fixed while closing M1

- **Quadratic first scan.** The first 100k run took 32 minutes. The case/Unicode
  collision check read every location of the folder because SQLite preferred the
  `(root, path)` index to skip a sort. Fixed with `ORDER BY +relative_path`; a
  query-plan test (`collision_check_uses_the_collision_index`) guards it. 20k files:
  87.8 s → 18.3 s; 100k: 1'940 s → 106 s.
- **Search index written twice per new medium.** Removed the redundant trigger on
  asset inserts (ADR 0020).
- From the E2E suite (PR #12): a scan finishing before its start response stayed
  "running" in the UI, and an import could hang on "Copying…".

## Open after M1 (moved, not blocking the gate)

- Benchmarks with real camera files (larger files, HEIC, video), a 1M real-file run,
  a reference device with a GPU, Windows and macOS runs.
- A search term that matches nearly everything is the slowest case (≈ 120 ms, more
  under load); a maintained count or a cap on the counted total would bound it.
- Desktop E2E (WebKitGTK, WebView2, WKWebView), installers and bundled media tools
  (M7; packaging note under PKG-01).
- Search inside IPTC/XMP descriptions and keywords (LIB-04.1), manual album order and
  covers (LIB-03.1), similar photos (LIB-03.5, M2), applying an export to a library
  (LIB-04.4), watchers and pause/resume (LIB-01.4).
