# 0009 Dependency and license policy

- Status: Accepted
- Date: 2026-12-17
- Requirements: LEG-01, LEG-02, SEC-01.5

## Context

The product license and business model are open; commercial distribution must remain
possible. Native media libraries and codecs carry LGPL/GPL and patent questions.
Versions must be pinned and justified.

## Decision

- **No product license is chosen** until the owner decides. Workspace crates are
  `publish = false` and have no `license` field. *Update 2026-12-19: the owner chose
  AGPL-3.0-only, see ADR 0032.*
- Rust: versions pinned in `Cargo.toml` (exact minor/patch where behaviour matters) and
  locked by `Cargo.lock`; toolchain pinned in `rust-toolchain.toml`.
  JavaScript: exact versions, `package-lock.json` committed.
- Allowed licenses for linked Rust dependencies: permissive licenses plus MPL-2.0
  (file-level copyleft), enforced by `cargo-deny` in CI (`deny.toml`). Strong copyleft
  (GPL/AGPL/LGPL-only) is not linked.
- Native tools (libvips LGPL-2.1+, LibRaw LGPL-2.1/CDDL-1.0, libheif LGPL-3.0+, FFmpeg
  LGPL or GPL depending on the build) are used as separate programs (ADR 0003). Which
  builds are shipped with installers is decided only after a distribution review:
  only LGPL builds of FFmpeg without GPL/nonfree components, with source offers and
  notices; codec patent questions (H.264/HEVC) recorded, not assumed away.
- No telemetry, no external network calls by default.
- Every new dependency: purpose, license, maintenance status and alternatives noted in
  the commit or an ADR; `docs/legal/license-inventory.md` updated.

## Alternatives considered

- Choosing MIT/Apache or AGPL now: a product decision outside the implementation scope.
- Linking FFmpeg/libvips via FFI: tighter license coupling (LGPL relinking duties) and
  crash risk (ADR 0003).

## Consequences

- Installers (M7) are blocked on the distribution review of the native tool builds.
- `cargo-deny` also fails on known advisories and unknown sources.
