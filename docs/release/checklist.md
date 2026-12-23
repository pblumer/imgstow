# Release checklist (beta)

Every item must be done, or explicitly blocked with a reason, before `v0.1.0-beta.1` is tagged (ADR 0068; specification §14). Status: **Done**, **Open**, **Blocked** (with the reason). The M7 step that closes an item is named in brackets.

## Product

| Item | Status | Evidence |
| --- | --- | --- |
| Source builds from a clean checkout with the documented commands | Done | README "Build"; CI builds every job from a fresh checkout |
| Web UI in English and German (CH), no dead controls or demo features | Done | `i18n.test.ts` checks every key in both languages; `tests/e2e/specs/25-walkthrough.spec.ts` opens every screen in both, photographs it and finds message keys, English left in German and unnamed controls |
| Clear error messages; features that are not offered are hidden or marked as such | Done | Errors lead with a sentence in the interface's language; missing media tools say what does not work and what to do; a file without a preview says so (M7 step 6) |
| Clean exit: a whole library exported with verified originals and metadata, and readable by a new installation | Done | `a_library_leaves_with_everything_and_arrives_in_a_new_installation` and `…_leaves_postgres_for_a_new_installation`: the real server, the export checked without imgstow, the old installation removed, a new one takes everything in; edits are exported since this step |

## Artefacts

| Item | Status | Evidence |
| --- | --- | --- |
| Headless server binary for Linux x86_64 and ARM64 | Done | `release.yml` job `server`: archive unpacked and smoke-tested (ADR 0069) |
| Server image on GHCR, x86_64 and ARM64, versioned, no `latest` | Done with the tag | Jobs `image` and `image-manifest` run on the tag; until then the image is built and smoke-tested in CI (ADR 0058, 0069). The package starts private on GHCR: the owner makes it public |
| Compose examples without real passwords, buckets, keys or addresses | Done | `deploy/compose`, `deploy/cloud`; passwords without defaults |
| Linux: Arch package and .deb using the distribution's libvips and FFmpeg | Done | Jobs `arch` and `deb` (x86_64, arm64): installed, self-test with every tool found (ADR 0069) |
| Windows MSI and macOS DMG (universal), unsigned, early beta: media tools installed by the user (winget, Homebrew) | Done | Jobs `windows` and `macos`: installed or mounted, self-test; `docs/operations/desktop.md` |
| Every artefact installed and smoke-tested in CI | Done | `release.yml` on every packaging change and on the tag |
| Signing and notarization | Blocked: no certificates; signing needs the owner's separate approval | Release notes say so |
| Media tools bundled (own LGPL builds) | Done: Windows since 0.1.0-beta.3, macOS from 0.1.0-beta.4 on (LEG-02) | ADR 0073, 0074; `media-tools.yml`, `media-tools-macos.yml`. Per release: the tools were started on Apple silicon at least once, not only on the Intel fallback |

## Documentation

| Item | Status | Evidence |
| --- | --- | --- |
| API definition and version model | Done | `docs/api/openapi.json`, ADR 0059, ADR 0068 |
| Architecture overview, data model, ADRs, design system and wireframes | Done | `docs/architecture`, `docs/adr`, `docs/design` |
| Capability matrix per platform and operating model | Done | `docs/manual/capabilities.md`; formats in `docs/formats/support-matrix.md` |
| Installation, update, backup and restore for the server and the cloud profile | Done | `docs/operations/server.md`, `backup.md`, `cloud.md` |
| User manual in German and English: first installation, folders, NAS, S3, Apple and Google import, permissions, editing, export, backup, restore, portability, troubleshooting, limits | Done | `docs/manual/en.md`, `docs/manual/de.md` (labels as in the interface) |
| Release notes with known limits, unsigned artefacts and the MSI version mapping | Done | `docs/release/notes-0.1.0-beta.1.md`, the text of the GitHub pre-release |

## Quality and security

| Item | Status | Evidence |
| --- | --- | --- |
| No known critical security or data-loss bugs | Done | [Security review M7](../security/review-m7.md), checked again in step 7; no GitHub issue open |
| Dependency audits clean (cargo-deny, npm audit) | Done | CI jobs `dependencies` and `web` |
| SBOM and licence notices for every artefact | Done | `scripts/notices.mjs` (ADR 0070): `THIRD-PARTY-NOTICES.txt` in every artefact, a CycloneDX SBOM beside it; CI job `notices` for every target |
| Test report: platform matrix, results, benchmarks, data integrity, crash recovery, storage and import contracts, security and licence inventory, blockers | Done | `docs/release/test-report-0.1.0-beta.1.md` |
| One version everywhere, matching the tag | Done | `scripts/version.mjs check` in CI (ADR 0068) |
