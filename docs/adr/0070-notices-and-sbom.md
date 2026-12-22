# 0070 Third-party notices and SBOM

- Status: Accepted
- Date: 2026-12-22
- Requirements: SEC-01.5 (SBOM, licence notices), LEG-01 (licence compliance), PKG-01
- Builds on: ADR 0032 (AGPL), ADR 0058 (image notices), ADR 0069 (packaging)

## Context

The beta ships seven kinds of artefact. Each one contains hundreds of Rust crates and a few web packages, and the image also contains Debian packages.

What the licences require:
- MIT, BSD and Apache-2.0 require their notices to travel with the program.
- MPL-2.0 requires that recipients learn where the source is.

The specification asks for an SBOM and licence notices for every artefact.

So far only the server image collected licence files, with a shell loop in the Dockerfile. Crates that ship no licence file were listed there without any text.

## Decision

`scripts/notices.mjs` writes both files for one artefact. It needs no dependencies.

Its inputs are:
- `cargo tree` for the artefact's program and target, normal dependencies only;
- the licence files of the crates in Cargo's registry;
- the web app's lock file for the packages bundled into the web UI;
- for the image, the Debian packages that `dpkg-query` lists.

It writes:
- **`THIRD-PARTY-NOTICES.txt`**: every component with its licence expression, then every licence text. Identical texts appear once, with every component that ships them.
  - Crates without a licence file get the standard MIT or BSD-3-Clause text, with their authors from their `Cargo.toml` as copyright holders.
  - MPL-2.0 crates get the notice of the licence and where their source is.
  - Any other licence without a file stops the script.
- **`<artefact>.cdx.json`**: CycloneDX 1.6.
  - Every component has its purl and licence expression.
  - Crates carry the SHA-256 from `Cargo.lock`, npm packages the SHA-512 from the lock file.
  - The timestamp is the commit's (or `SOURCE_DATE_EPOCH`), and the serial number is derived from the content, so the same commit produces the same SBOM.

Where they go:

| Artefact | Notices | SBOM |
| --- | --- | --- |
| Server archives | In the archive | `imgstow-server-<v>-linux-<arch>.cdx.json` |
| .deb, MSI, DMG | Tauri resources beside the program, with `LICENSE` | `imgstow-desktop-<v>-<platform>.cdx.json` |
| Arch package | `/usr/share/licenses/imgstow/` (`check()` makes it) | `imgstow-<v>-arch-x86_64.cdx.json` |
| Server image | `/usr/share/doc/imgstow/third-party`, as before (ADR 0058) | `imgstow-server-image-<v>-<arch>.cdx.json`, with the Debian packages |

The SBOMs are attached to the draft pre-release with the artefacts and listed in `SHA256SUMS`.

The CI job `notices` runs the script for the server and for the desktop app on every target. A new crate without a licence file under an unhandled licence therefore fails the pull request that brings it, not the release.

The web packages in the bundle are named in the script: the runtime dependency `@tauri-apps/api` and the parts of Svelte the compiled code imports (`svelte`, `clsx`, `esm-env`). A new runtime dependency of `apps/web` stops the script until it is added there.

## Consequences

- libvips and FFmpeg are not part of the desktop artefacts, and the notices say so. In the image they are Debian packages, with their copyright files and Debian's sources.
- The notices are plain text. There is no "About" screen with licences yet: the settings name the licence and link to the source (AGPL §13).
- A licence the script does not know without a file needs a deliberate addition, which is reviewed like a new licence in `deny.toml`.
