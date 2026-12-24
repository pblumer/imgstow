# Test report: imgstow 0.1.0-beta.5

Date: 2026-12-24. Source: `main` after PR #97 (`f39d84f`), plus the version change. The tag builds the same tree again in CI before anything is published.

Compared with 0.1.0-beta.4, this version changes RAW metadata, the colours of previews, the check of free space on Windows and the check for network volumes on macOS. Everything else in the test reports of [0.1.0-beta.1](test-report-0.1.0-beta.1.md), [0.1.0-beta.2](test-report-0.1.0-beta.2.md), [0.1.0-beta.3](test-report-0.1.0-beta.3.md) and [0.1.0-beta.4](test-report-0.1.0-beta.4.md) still applies. The catalog schema, the export format and the bundled media tools did not change.

## What changed and how it was tested

| Change | Tests |
| --- | --- |
| Capture time, camera, lens and position from every RAW format (ADR 0076) | `real_cameras` with one real CC0 file for each of the eight formats; synthetic containers and property tests of damaged files on every platform |
| Pictures converted to sRGB | `real_raw_photos_are_upright_and_well_exposed` with the same files, `wide_gamut_photos_keep_their_colours` |
| Both with the media tools of the packages | `release.yml` run 51584487547: the tools of the Windows installer, and those of the macOS app on Apple silicon. Sizes and average brightness are the same as on Arch Linux |
| Old thumbnails rendered again, or kept while the original is away | `outdated_thumbnails_are_rendered_again_or_kept_while_the_original_is_away` |
| Free space on Windows (ADR 0027) | In CI on a virtual disk of 64 MB: an import and an export are refused and nothing is written. A mapped network drive reports its free space |
| Data folder on a network volume refused (ADR 0075) | In CI on a real NFS mount (macOS) and a mapped drive (Windows): opening the catalog fails and writes nothing |

## Results

| Suite | Result |
| --- | --- |
| Rust, every test with the media tools required (Arch Linux) | 440 passed, 1 ignored (the 100'000-file benchmark) |
| Web unit tests | 99 passed; `svelte-check` and ESLint clean |
| Browser tests on SQLite and on PostgreSQL, at `f39d84f` | 114 passed on each |
| CI of `main` at `f39d84f` (run 51594236615): Arch Linux, Windows, macOS 15 (on Intel), desktop E2E, Docker x86_64 and arm64, notices and SBOM, cargo-deny | Passed. The run as a whole is marked as failed because GitHub had no Apple silicon machine for one job; the same tests passed on Intel instead |

## Not verified

- More than one camera per RAW format.
- RAW previews in the server image: checked by hand only, with Debian's libvips 8.16. The ORF sample gives no picture, the NEF sample only one of 160 × 120 pixels.
- The downloaded macOS app on a personal Mac: whether Gatekeeper lets the bundled tools start after the app was allowed.
- The Windows installer on a personal computer; it was installed on GitHub's Windows Server 2025 only.
- HEIC photos and HEVC videos have no preview with the tools in the Windows installer and the macOS app. That is intended.

## Blockers and deviations

The artefacts are not signed (no certificates).
