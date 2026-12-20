# M2 exit report (Photo)

Date: 2026-12-20. Gate from the specification (§13 M2): "original hash identical,
undo/redo, recipe restart, preview/render golden tests, format matrix, real export
file". Scope: viewer, compare, slideshow, non-destructive editor, RAW, histogram,
curves, filters, presets, XMP, batch operations and export. Evidence keys (L1, CI, E2):
[traceability.md](traceability.md).

**Result: the gate is met on Linux.** Every criterion has an automated test that runs
locally (Arch Linux, libvips 8.19, `IMGSTOW_REQUIRE_MEDIA_TOOLS=1`) and in CI. macOS and
Windows run the core tests in CI without media tools, so the rendering criteria are
verified on Linux only (same deviation as at M0 and M1). RAW stays unverified (see
below).

## Criteria

| Criterion | Evidence | Result |
| --- | --- | --- |
| Original hash identical | Integration: `edited_photos_are_exported_without_touching_originals`, `presets_are_saved_shared_and_applied_to_many_photos`, `edits_and_their_history_survive_a_restart` (bytes and modification times); media: `exports_write_every_format_with_profile_and_size`, `format_matrix_renders_thumbnails_and_edits` (digest before/after per format); E2E "originals are untouched" at the end of the viewer, editor, photo export and preset specs (08–11), plus every M1 spec | Passes in CI on every change. An edit is a recipe in the catalog; no code path writes to an original |
| Undo/redo | HTTP `edit_variants_over_http` (undo, redo, dropped redo branch, conflicts on a stale revision, smart album "edited"); E2E 09 "sliders save revisions; undo and redo move through them", "rotating drops the redo branch"; E2E 11 "a preset is applied … photo by photo undoable" | Passes |
| Recipe restart | **New:** integration `edits_and_their_history_survive_a_restart`. A first process edits three times and undoes once, then closes its catalog. A second process opens the same data with an empty cache and finds the same variant, recipe, head (2 of 3) and concurrency token. It renders the same pixels and continues redo and undo down to the unedited picture. E2E 09 "the history survives a restart of the page" | Passes |
| Preview/render golden tests | Media `edit_results_match_the_golden_files`: seven committed results of fixed recipes on a synthetic picture, at most one 8-bit step apart. `edited_renders_apply_orientation_then_the_recipe`. **New:** integration `the_preview_shows_what_the_export_writes`: an edited photo's preview equals its lossless export encoded the same way (mean < 0.05, max ≤ 2 steps) | Passes. Preview and export use one render path (ADR 0033, 0036) |
| Format matrix | [support-matrix.md](../formats/support-matrix.md); metadata `format_matrix_reads_size_orientation_and_capture_time`; media `format_matrix_renders_thumbnails_and_edits`; fixtures for JPEG, PNG, WebP, TIFF 8/16 bit, HEIC, AVIF and animated GIF | JPEG, PNG, WebP, TIFF, HEIC/HEIF, AVIF and GIF are verified. RAW is unverified |
| Real export file | Media `exports_write_every_format_with_profile_and_size`: JPEG, PNG, TIFF and WebP checked with `vipsheader`, including loader, size, bit depth, sRGB profile and no EXIF. Integration `edited_photos_are_exported_without_touching_originals`: sidecars, GPS removal, unique names, the video skipped. E2E 10: the editor exports a PNG with a sidecar, and the grid exports a selection | Passes |

Totals at the gate: Rust 249 tests (L1), web unit tests 81, browser E2E 64 steps (E2).
All are green locally and in CI.

## Scope delivered

| Spec item | Where | ADR |
| --- | --- | --- |
| Viewer, compare, slideshow | 2048 px preview, full screen, zoom/pan, filmstrip, slideshow, two media side by side, video playback with byte ranges | — |
| Non-destructive editor | Geometry (rotate, flip, straighten, crop), light, colour, curves, details, vignette, live histogram, before/after, auto tone; recipes with revisions and variants | 0033, 0034, 0036 |
| Presets, batch operations | Presets saved, shared as JSON and applied to a selection as a job, each photo undoable on its own | 0037 |
| Export | JPEG/PNG/TIFF/WebP, size, quality, 16 bit, sRGB, sidecars, GPS removal; never over an original | 0035 |
| XMP | Marks merged into sidecars of managed folders with a three-way merge; unknown content kept | 0038 |
| Beyond the list | Similar photos (LIB-03.5), map view (LIB-02.6), property tests of parsers (QA-06) | 0039, 0040, 0041 |

## Found and fixed while closing M2

- **Sidecar merge never settled for tags with `|`** (found by the property tests,
  ADR 0041). Such tags now stay out of Lightroom's hierarchy.
- **Similar photos:** hashing the thumbnail was too noisy, so the original is hashed.
  Clustering went from 33 s to 0.4 s (ADR 0039).
- **Map:** a covering index brought grouping from 1.2 s to 0.42 s at 250'000 positions
  (ADR 0040).

## Deviations and open items (moved, not blocking the gate)

- **RAW (MED-01.2):** cataloged and decoded through libvips/LibRaw, but
  **unverified**. No licensed samples per camera family exist, so no support is
  claimed. Needed: licensed sample files (owner decision on sources).
- **Live/Motion Photo pairs (LIB-02.5, MED-01.3):** moved to M3 with video.
- **macOS/Windows rendering:** CI runners have no media tools; verified at M7 with
  bundled tools.
- **Coverage-guided fuzzing** with `cargo-fuzz` needs a nightly toolchain (ADR 0041).
- **Not in M2:** local tile cache for the map, heat map, map in the details panel,
  playing GIF animations, editor features beyond the spec (masks, healing, lens
  profiles).
- **From M1, still open:** CAT-07 network mounts and the NAS test (moved after M2 with
  the owner's agreement), installers and bundled media tools (M7).
