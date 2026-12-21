# 0068 Versions and releases

- Status: Accepted
- Date: 2026-12-22
- Requirements: ARC-04 (versioned API and formats), PKG-01 (installers), DOC-02 (release notes), SEC-01.5 (release blockers)
- Builds on: ADR 0059 (API compatibility), ADR 0061 (backups), ADR 0063 (PostgreSQL)

## Context

M7 delivers the beta. The owner decided on 2026-12-22:
- Artefacts are built in CI from a tag and published as a GitHub pre-release.
- The server image goes to the GitHub Container Registry under the beta's version, with no `latest`.
- Nothing is signed without certificates, and the release notes say so.
- Linux is delivered in full: an Arch package and a .deb that depend on the distribution's libvips and FFmpeg.
- Windows and macOS are an "early beta": unsigned installers without bundled media tools, which people install themselves with winget or Homebrew.
- There is no fixed date. The beta is tagged when the release checklist is complete.

The version so far, `0.1.0-m0`, stood in six files and named a milestone long past.

## Decision

**One version, SemVer, in every file that names it:**
- the workspace version in `Cargo.toml`, which every crate inherits;
- the web app and E2E packages with their lock files;
- `tauri.conf.json`;
- the generated `docs/api/openapi.json` and `api-types.ts`.

`node scripts/version.mjs set <version>` writes the version and changes only those fields. `check` compares all of them and runs in CI. `check v<version>` also compares a tag.

The version names the release, not the milestone:

| Version | Meaning |
| --- | --- |
| `0.1.0-beta.0` | Development towards the first beta (now) |
| `0.1.0-beta.1` | The first beta, tag `v0.1.0-beta.1` |
| `0.1.0-beta.N` | Later betas |
| `0.1.0` | The first release |

**What the version does not promise.** Compatibility is carried by numbers of its own:

| What | Number | Rule |
| --- | --- | --- |
| API | `/api/v1`, `api_revision` (ADR 0059) | Revisions only add; a breaking change is `/api/v2` |
| Catalog | migration number (`migrations/sqlite`, `migrations/postgres`) | Migrated forward at start; an older version refuses a newer catalog |
| Operator registry | `migrations/operator` | Migrated forward when the operator connects |
| Backups | manifest `format` and schema (ADR 0061) | An older schema is migrated on restore; a newer one is refused |
| Exports | `export-v1` (`docs/formats/export-v1.md`) | Readers ignore unknown fields |
| XMP sidecars | standard namespaces | Unknown namespaces are kept |

**Releases** are cut from `main` with a checked tree:
1. The [release checklist](../release/checklist.md) is complete.
2. `scripts/version.mjs set` sets the version; the API document and types are regenerated.
3. A tag `v<version>` is pushed; the release workflow builds the artefacts and attaches them to a draft pre-release.
4. The release notes are added.
5. The owner publishes the pre-release.

Critical known vulnerabilities, or known data-loss bugs, block a release (SEC-01.5).

**A constraint for packaging.** The Windows MSI (WiX) accepts only numeric versions. Step 2 maps `0.1.0-beta.N` to a numeric MSI version and records the mapping in the release notes.

## Consequences

- Health, backup manifests, exports, sidecars and the OpenAPI document name the same version.
- A forgotten file fails CI, not the release.
- Milestone names stay in the planning documents and leave the version.
- Publishing remains the owner's step: CI prepares a draft and never publishes by itself.
