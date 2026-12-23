# Test report: imgstow 0.1.0-beta.4

Date: 2026-12-23. Source: `main` after PR #93 (`d49d256`), plus the version change and corrected instructions for the first start on macOS. The tag builds the same tree again in CI before anything is published.

Compared with 0.1.0-beta.3, this version changes the macOS app and MP4 export on macOS. Everything else in the test reports of [0.1.0-beta.1](test-report-0.1.0-beta.1.md), [0.1.0-beta.2](test-report-0.1.0-beta.2.md) and [0.1.0-beta.3](test-report-0.1.0-beta.3.md) still applies. The catalog and the export format did not change.

## What changed and how it was tested

| Change | Tests |
| --- | --- |
| Own universal LGPL builds of libvips 8.19.0 and FFmpeg 8.1.4 for macOS (ADR 0074) | `media-tools-macos.yml` on Apple silicon (run 51383981611) and on Intel (run 51402492537): loaders, encoders and licence of the builds, then imgstow's media tests with exactly these tools |
| They need nothing but macOS 12 and each other | `packaging/macos/bundle.py` stops the build otherwise; it checks both architectures of every file |
| The app brings them | `release.yml`: the image opened, the signature of every tool checked, and the self-test of the app found libvips 8.19.0 and FFmpeg 8.1.4, on Apple silicon (run 51383981611) and on Intel (run 51393974675) |
| MP4 export with the encoder of macOS | `videotoolbox_makes_mp4_without_x264`, on Apple silicon and Intel; `videotoolbox_gets_a_bit_rate_for_the_exported_size` |
| Licences and sources of every bundled library, GLib's LGPL text included | `packaging/collect.py` stops the build for an unknown source or a missing licence |

## Results

| Suite | Result |
| --- | --- |
| Rust, every test with the media tools required (Arch Linux) | 429 passed, 1 ignored (the 100'000-file benchmark) |
| Web unit tests | 99 passed; `svelte-check` and ESLint clean |
| Browser tests on SQLite and on PostgreSQL, at `d49d256` | 114 passed on each |
| CI of `main` at `d49d256`: Arch Linux, Windows, macOS 15 (on Intel), desktop E2E, Docker x86_64 and arm64, notices and SBOM, cargo-deny | Passed |

## Not verified

- The downloaded macOS app on a personal Mac: whether Gatekeeper lets the bundled tools start after the app was allowed. GitHub's machines do not put the app in quarantine.
- Decoding RAW photos of a real camera, also with the LibRaw in the installers.
- The Windows installer on a personal computer; it was installed on GitHub's Windows Server 2025 only.
- HEIC photos and HEVC videos have no preview with the tools in the Windows installer and the macOS app. That is intended.

## Blockers and deviations

The artefacts are not signed (no certificates).
