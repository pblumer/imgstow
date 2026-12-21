# Architecture overview

Status: M0 (2026-12-17). Describes what exists in code; planned parts are marked
*planned*. Decisions and their reasons are in [docs/adr](../adr/README.md).

## Context

```mermaid
flowchart LR
    User((User)) --> Desktop["imgstow desktop<br/>(Tauri 2, system WebView)"]
    User --> Browser["Browser"]
    Browser -->|"HTTP on loopback<br/>session cookie"| Server["imgstow-server<br/>(headless)"]
    Desktop -->|"embedded host,<br/>loopback, random port"| Core
    Server --> Core["Rust core<br/>(application + adapters)"]
    Core --> Folders[("Referenced folders<br/>read-only originals")]
    Core --> DataDir[("Data directory<br/>catalog.sqlite3, thumbnail cache")]
    Core --> Tools["libvips · LibRaw · FFmpeg<br/>(subprocesses)"]
```

No component talks to the internet on its own. The only inbound interface is the
HTTP API: on a loopback address (ADR 0006), or for a server in remote mode over HTTPS,
built in or behind a trusted reverse proxy (ADR 0058).

## Containers and crates

```mermaid
flowchart TD
    subgraph hosts [Composition roots]
        desktop["apps/desktop<br/>Tauri host, select_folder"]
        server["apps/server<br/>build_app, start, CLI"]
    end
    web["apps/web<br/>Svelte SPA (embedded)"]
    api["crates/api<br/>axum routes, auth, OpenAPI, SPA serving"]
    app["crates/application<br/>use cases, ports, scan, thumbnails, policies"]
    domain["crates/domain<br/>IDs, paths, capture time, formats"]
    catalog["crates/catalog<br/>SQLite adapter, migrations"]
    storage["crates/storage<br/>file system adapter"]
    metadata["crates/metadata<br/>EXIF, vipsheader, ffprobe, process runner"]
    media["crates/media<br/>vipsthumbnail, ffmpeg posters"]

    desktop --> server
    desktop --> api
    server --> api
    server --> catalog
    server --> storage
    server --> metadata
    server --> media
    api --> app
    api -.->|tests only| catalog
    api -.->|serves| web
    catalog --> app
    storage --> app
    metadata --> app
    media --> app
    media --> metadata
    app --> domain
```

Arrows are Cargo dependencies; `api` uses `catalog` and `storage` only as
dev-dependencies for its HTTP tests.
Adapters never depend on each other except `media` reusing the subprocess runner of
`metadata`. Planned crates (`importer`, `jobs`, `auth`, S3 storage, PostgreSQL catalog)
are added along the same rule (ADR 0001).

## Ports

| Port (`crates/application/src/ports.rs`) | Adapter (M0) | Planned adapters |
| --- | --- | --- |
| `CatalogRepository` | `SqliteCatalog` | PostgreSQL (M6) |
| `StorageProvider` | `FilesystemStorage` (read-only) | managed FS writes (M1), S3 (M4) |
| `MetadataReader` | `MediaMetadataReader` (kamadak-exif, vipsheader, ffprobe) | XMP/IPTC sidecars (M1/M2) |
| `ThumbnailRenderer` | `MediaRenderer` (vipsthumbnail, ffmpeg) | previews, editor pipeline (M2) |

## Runtime view: scanning a referenced folder

```mermaid
sequenceDiagram
    participant UI as SPA
    participant API as api
    participant App as application::App
    participant Scan as scan task
    participant FS as FilesystemStorage
    participant Meta as MetadataReader
    participant Cat as SqliteCatalog

    UI->>API: POST /api/v1/folders/{id}/scans
    API->>App: start_scan(root)
    App->>Cat: create job (running), refuse a second active scan
    App-->>API: Job
    API-->>UI: 202 Job
    App->>Scan: spawn (bounded, cancellable)
    loop every media file (walk does not follow links)
        Scan->>FS: next DiscoveredFile (confined to root)
        Scan->>Cat: find_location(root, path)
        alt size + mtime unchanged and metadata current
            Scan->>Cat: mark seen
        else new or changed
            Scan->>FS: streaming SHA-256
            Scan->>Meta: read (subprocess, timeout)
            Scan->>Cat: insert / update location + asset
        end
    end
    alt walk complete, root reachable and not empty
        Scan->>Cat: mark unseen locations missing (never delete)
    end
    Scan->>Cat: finish job (counts, issues)
    Scan-->>API: job event (created, progress, finished)
    API-->>UI: SSE on /api/v1/libraries/{id}/events
```

Thumbnails are rendered lazily on `GET /api/v1/assets/{id}/thumbnail`: the cache key is
library + SHA-256 + edge size; writes are atomic (temp file + rename); failures are
remembered per generator version so broken files are not retried on every request.

## Deployment profiles

| Profile | Status | Process | Bind | Folder policy | Data |
| --- | --- | --- | --- | --- | --- |
| DEP-01 desktop | Implemented (Linux verified) | `imgstow-desktop` embeds the host | `127.0.0.1:0` | any local folder via native dialog | OS app data dir |
| DEP-02 family server | Partial: headless binary and image; remote mode with built-in TLS or a trusted proxy (ADR 0058) | `imgstow-server`, `deploy/docker`, `deploy/compose` | `127.0.0.1:8787`; other addresses only with `--public-url` and TLS or a trusted proxy | `--media-root` allow-list | `--data-dir` (`/data` in the image) |
| DEP-03 hybrid | Planned (M5) | | | | |
| DEP-04 web/cloud | Planned (M6) | | | | |

## Cross-cutting rules

- Originals are never written (ADR 0004); thumbnails are disposable.
- Every external input is untrusted: media files go only to subprocesses with
  timeouts (ADR 0003); paths are confined; JSON bodies are size-limited.
- Errors: one `AppError` enum mapped to one JSON error shape; internal details only
  in logs.
- API versioning: path prefix `/api/v1`; the OpenAPI document is committed and checked
  for drift (ADR 0007).
- Logging via `tracing`; no keys, cookies or file contents in logs.

See also: [data model](data-model.md), [threat model](../security/threat-model.md).
