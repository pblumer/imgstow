# 0069 Packaging

- Status: Accepted
- Date: 2026-12-22
- Requirements: PKG-01 (installers), DEP-01 (server binaries), DEP-02 (image), QA-05 (native smoke tests)
- Builds on: ADR 0058 (server image), ADR 0068 (versions and releases)

## Context

The owner decided how the beta ships (ADR 0068):
- Linux in full, using the distribution's media tools.
- Windows and macOS as an "early beta", unsigned, without bundled tools.
- The server image on GHCR.

Each artefact must be installed and tested on its platform before a release.

## Decision

The workflow `.github/workflows/release.yml` builds every artefact. It runs on pull requests that touch packaging, on demand, and on a tag.

| Artefact | Built on | Media tools | Smoke test |
| --- | --- | --- | --- |
| `imgstow-server-<v>-linux-{x86_64,arm64}.tar.gz` | Ubuntu 24.04 (glibc 2.39+) | Installed by the operator | Unpacked, started, health, version, web UI |
| `imgstow_<v>_{amd64,arm64}.deb` (desktop) | Ubuntu 24.04, Tauri bundler | `Depends: libvips-tools, ffmpeg` | `apt install`, self-test with every tool found |
| `imgstow-<pkgver>-1-x86_64.pkg.tar.zst` (desktop and server) | Arch Linux, `makepkg` with `packaging/arch/PKGBUILD` | `depends=(libvips ffmpeg)` | Self-test in `check()`; `pacman -U`, desktop self-test with tools, server smoke |
| `imgstow_<v>_x64_en-US.msi` | Windows 2025, Tauri bundler (WiX) | The user, with winget | `msiexec /qn`, self-test, uninstall |
| `imgstow_<v>_universal.dmg` | macOS 15, Tauri bundler | The user, with Homebrew | Mounted; both architectures present; ad-hoc signature valid; self-test |
| `ghcr.io/pblumer/imgstow-server:<v>` | Natively per architecture (tag only) | In the image | `deploy/docker/smoke.sh` before the push |

**Self-test.** `imgstow-desktop --self-test <report.json>` tests an installed app without a window:
- it starts the embedded API with an empty data folder;
- it asks for the API's health over loopback;
- it writes the version and the media tools it found to the report.

On Windows the report is a file because a window app has no console. `packaging/smoke-desktop.sh` checks the report.

**Finding the tools.** The tools are looked for in this order:
1. A bundled `tools` folder.
2. A `tools` folder in the app's data folder, for tools that cannot be installed system-wide, such as libvips, which winget delivers only as an archive.
3. `PATH`.
4. The folders package managers use, which an app started from the desktop does not have on its `PATH`:
   - `/opt/homebrew/bin` and `/usr/local/bin` on macOS;
   - winget's `Links` on Windows.

The sidebar already names the tools that are missing.

**Versions of the packages.**
- pacman forbids a hyphen, so `0.1.0-beta.1` becomes `0.1.0beta.1`; it still sorts before `0.1.0`.
- Windows Installer compares only three numeric fields, so `X.Y.Z-name.N` becomes `X.Y.(Z·100+N)` and `X.Y.Z` becomes `X.Y.(Z·100+99)`. For example, `0.1.0-beta.1` is MSI `0.1.1` and `0.1.0` is `0.1.99`. Pre-releases may count up to 98.
- `scripts/version.mjs msi` and `arch` compute both.

**Not signed.**
- The MSI is unsigned: SmartScreen warns, and the user has to choose "Run anyway".
- The DMG has an ad-hoc signature. Apple silicon runs nothing unsigned, but the app is not notarized, so Gatekeeper asks once. The user opens it with Control-click → Open, or under System Settings → Privacy & Security.
- Signing and notarization need certificates and the owner's separate approval.

**Image.** Only a tag pushes the image:
- each architecture to `<v>-amd64` and `<v>-arm64`;
- then one tag `<v>` for both.

There is no `latest`. The image carries `org.opencontainers.image.source`, so GHCR links it to the repository. A new package on GHCR starts private, and the owner makes it public.

**Draft.** A tag creates a draft pre-release with every artefact and `SHA256SUMS`. The draft needs `docs/release/notes-<v>.md`, and the owner publishes it.

## Consequences

- The workflow does not run on every pull request, because building every installer is slow. Each step 2 to 7 change that touches packaging runs it.
- An AppImage, bundled tools for Windows and macOS (LEG-02), and packages for other distributions are not part of the beta.
- The .deb needs Debian 13 or Ubuntu 24.04 or newer, because of WebKitGTK 4.1 and glibc.

## Update 2026-12-22: Intel runner as fallback for the DMG

GitHub had no Apple silicon runner for hours while `v0.1.0-beta.2` was built, and without the DMG there is no draft. The job `macos-intel` now builds and smoke-tests the same universal DMG on `macos-15-intel`, but only when the job `macos` did not succeed. The draft needs one of the two.

The smoke test runs the architecture of its runner: on the fallback the x86_64 half of the app is started and the arm64 half is only checked for presence. `gh workflow run release.yml -f intel_dmg=true` tests the fallback.

## Update 2026-12-23: the same fallback for the macOS tests

`ci.yml` also lost its macOS job to missing runners in most runs. Its job `macos-intel` now runs the same tests on `macos-15-intel`, but only when the job `macos` was cancelled, which is how GitHub ends a job that never got a runner. Failed tests end the job as failed and are not repeated on Intel, so the fallback cannot hide an error that only Apple silicon has. The run as a whole stays red in both cases; read the two jobs. `gh workflow run ci.yml -f intel_macos=true` tests the fallback.
