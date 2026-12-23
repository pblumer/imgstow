# 0074 Media tools in the macOS app

- Status: Accepted
- Date: 2026-12-23
- Requirements: LEG-02 (distributable native tool builds), PKG-01, SEC-01.5
- Builds on: ADR 0069 (packaging), ADR 0070 (notices, SBOM), ADR 0072 (encoder of the system), ADR 0073 (Windows)

## Context

On macOS people had to install libvips and FFmpeg with Homebrew before imgstow showed a thumbnail. The owner decided the same rules as for Windows: own builds with LGPL parts only, the system's video encoder, no HEVC.

## Decision

- **Same sources as for Windows.** `packaging/macos/build-vips.sh` and `build-ffmpeg.sh` build the versions of ADR 0073 with the same formats and patches, every archive pinned by SHA-256. The build options follow `lovell/sharp-libvips`.
- **Universal.** Each architecture is built on its own, always as a cross build, and `bundle.py` joins them. So the result does not depend on the runner, and an Intel runner can stand in when GitHub has no Apple silicon.
- **`bundle.py` checks** that the files need nothing but each other and macOS, that both architectures have the same files, and that none needs a newer macOS than the app (12.0). It signs them ad hoc, without which Apple silicon runs nothing.
- **Place:** `Contents/Resources/tools` in the app. As on Windows, installed tools come first, so Homebrew's with HEVC and x264 are used where they exist.
- **LGPL.** libvips, GLib, libexif, libheif, LibRaw and FFmpeg's libraries are separate dylibs that can be replaced. Notices, SBOM and sources are handled as for Windows.
- **MP4** uses `h264_videotoolbox` with a bit rate for the exported size and frame rate, because VideoToolbox has a constant quality on Apple silicon only (ADR 0072).
- **Runners.** `media-tools-macos.yml` keeps what it built and tested until a recipe changes; an unchanged recipe needs no macOS runner.

## Consequences

- Updates of these libraries, security fixes included, are up to imgstow for macOS too.
- iPhone photos and videos (HEIC, HEVC) have no preview without Homebrew's tools.
- The tools are signed ad hoc like the app. Notarization would need each of them signed with a certificate.
- An Intel runner builds both halves but can start only the Intel one. A release whose jobs all ran on the fallback has its Apple silicon tools checked for architecture, dependencies and signature, not run; the media tests or the DMG self-test must have passed on Apple silicon before it is published.
