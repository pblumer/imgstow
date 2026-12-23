# Test report: imgstow 0.1.0-beta.3

Date: 2026-12-23. Source: `main` after PR #90 (`334a72d`), plus the version change and a fallback runner for the macOS tests in CI. The tag builds the same tree again in CI before anything is published.

Compared with 0.1.0-beta.2, this version changes the Windows installer, MP4 export and pausing a scan. Everything else in the test reports of [0.1.0-beta.1](test-report-0.1.0-beta.1.md) and [0.1.0-beta.2](test-report-0.1.0-beta.2.md) still applies. The catalog and the export format did not change.

## What changed and how it was tested

| Change | Tests |
| --- | --- |
| Own LGPL builds of libvips 8.19.0 and FFmpeg 8.1.4 for Windows (ADR 0073) | `media-tools.yml` on Windows: loaders, encoders and licence of the builds, then imgstow's media tests with exactly these tools |
| The MSI brings them | `release.yml` job `windows` (run 51245002176): installed, the self-test of the installed app found libvips 8.19.0 and FFmpeg 8.1.4 |
| Licences and sources of every bundled library | `packaging/windows/collect.py` stops the build for an unknown source or a missing licence |
| MP4 export with the encoder of Windows (ADR 0072) | `media_foundation_makes_mp4_without_x264`: all three qualities, on Windows in CI |
| A scan resumed at once can be paused and cancelled again | `a_scan_resumed_at_once_can_still_be_stopped`; it failed before the fix |

## Results

| Suite | Result |
| --- | --- |
| Rust, every test with the media tools required (Arch Linux) | 427 passed, 1 ignored (the 100'000-file benchmark) |
| Web unit tests | 99 passed; `svelte-check` and ESLint clean |
| Browser tests on SQLite, at `334a72d` | 114 passed |
| CI of `main` at `334a72d`: Arch Linux, Windows, macOS 15, Playwright E2E on SQLite and PostgreSQL, desktop E2E, Docker x86_64 and arm64, notices and SBOM, cargo-deny | Passed |

## Not verified

- Decoding RAW photos of a real camera, also with the LibRaw in the Windows installer.
- The Windows installer on a personal computer; it was installed on GitHub's Windows Server 2025 only.
- HEIC photos and HEVC videos have no preview with the tools in the Windows installer. That is intended.

## Blockers and deviations

The artefacts are not signed (no certificates). The macOS app does not bundle the media tools yet.
