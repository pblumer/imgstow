# 0001 Modular monolith with ports and adapters

- Status: Accepted
- Date: 2026-12-17
- Requirements: ARC-01, ARC-02, ARC-03, DEP-01, DEP-02

## Context

imgstow runs as a desktop app (DEP-01), a headless family server (DEP-02) and later as a
web/cloud profile (DEP-04). The specification requires one Rust core for all of them,
no business logic in Tauri commands, HTTP handlers, Svelte components or storage
adapters, and no microservices in the first version. Storage (file system, NAS, S3),
catalog database (SQLite, later PostgreSQL) and media processing must be replaceable.

## Decision

A Cargo workspace forming a modular monolith with explicit ports and adapters:

- `crates/domain`: identifiers, value types and invariants without I/O
  (`RelativeMediaPath`, `CaptureTime`, `MediaFormat`, status enums).
- `crates/application`: use cases (`App`), ports (`CatalogRepository`,
  `StorageProvider`, `MetadataReader`, `ThumbnailRenderer`), scan and thumbnail logic,
  policies (`FolderPolicy`). Depends only on `domain`.
- Adapters, each depending on `application` + `domain` only: `catalog` (SQLite),
  `storage` (file system), `metadata` (EXIF, libvips header, ffprobe), `media`
  (thumbnails).
- `crates/api`: HTTP transport (axum), authentication, OpenAPI; maps `AppError` to HTTP.
- Composition roots: `apps/server` (library `build_app` + binary) and `apps/desktop`,
  which reuses the server library, so both hosts wire the same core identically.

Crates are only created along real boundaries; `importer`, `jobs` and `auth` from the
proposed layout do not exist yet (jobs live in `application`, auth in `api`) and are
extracted when M1/M5 give them substance.

## Alternatives considered

- Single crate: faster to start, but nothing would stop the HTTP layer or the SQLite
  code from leaking into use cases; the PostgreSQL and S3 adapters would be harder.
- Separate services (catalog, media workers): contradicts the specification for the
  first version and DEP-01 (no server processes on the desktop).
- Hexagonal with traits in `domain`: ports need application types (jobs, pages), so
  they live in `application`; `domain` stays free of async and I/O.

## Consequences

- Dependency direction is enforced by Cargo (an adapter cannot be used by
  `application`). Tests use real adapters in `tests/integration`.
- Ports are `async_trait` objects (`Arc<dyn …>`); dynamic dispatch cost is negligible
  next to I/O.
- New hosts (e.g. a cloud profile) add a composition root, not a second implementation.
