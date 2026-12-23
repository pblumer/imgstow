# 0073 Media tools in the Windows installer

- Status: Accepted
- Date: 2026-12-23
- Requirements: LEG-02 (distributable native tool builds), PKG-01, SEC-01.5
- Builds on: ADR 0019 (untrusted media), ADR 0069 (packaging), ADR 0070 (notices, SBOM), ADR 0072 (encoder of the system)

## Context

On Windows people had to install FFmpeg and copy libvips into a folder by hand. Without them there are no thumbnails. The owner decided: bring own builds with LGPL parts only, use the system's video encoder, start with Windows, and leave HEIC out because of the patents on HEVC.

## Decision

- **libvips** is cross-compiled with the recipes of `libvips/build-win64-mxe`, at a pinned commit and compiler image (`packaging/windows/build-vips.sh`).
  - The base is its `web` variant, which has no GPL component.
  - Added: LibRaw for camera RAW, and PPM, which imgstow uses between the steps of an edit.
  - Left out: SVG, text, archives and palette images, which imgstow does not use.
- **FFmpeg** is cross-compiled from sources pinned by SHA-256 or commit (`packaging/windows/build-ffmpeg.sh`), with libvpx, Opus, dav1d, SVT-AV1 and Media Foundation, and without `--enable-gpl`. The build stops if FFmpeg does not report LGPL 2.1 or later.
- **HEVC** is not decoded: HEIC photos and HEVC videos show without a preview, and imgstow says that the decoder is missing. For FFmpeg's HEVC decoder this is provisional until the owner decides; `IMGSTOW_HEVC=1` would build it.
- **Installed tools come first.** `find_tool` looks in the user's own tools folder, on `PATH`, in the folders of the package managers, and only then in `tools` beside the program. Whoever has tools with HEVC or x264 keeps them.
- **LGPL.** The tools are separate programs with separate DLLs that can be replaced. Their licences are in `THIRD-PARTY-NOTICES.txt` and the SBOM. `packaging/windows/collect.py` stops the build for a source it does not know or without a licence file. The sources are attached to the release that has the MSI.
- **Checks on Windows**: loaders, encoders and licence, imgstow's media tests with these tools, and the self-test of the installed app, which must find all of them.

## Consequences

- Updates of libvips, FFmpeg and their libraries, security fixes included, are now up to imgstow for Windows. A new version needs a new release.
- The compiler image is not built by imgstow; its digest is pinned.
- H.264 decoding and AAC are part of FFmpeg and can be subject to patents in some countries.
- libvips takes about 25 minutes to build. The result is cached until its recipe changes.
