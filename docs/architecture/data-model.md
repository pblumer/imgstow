# Data model

Status: M0 (migrations `0001_init`, `0002_folders_and_metadata_version`). The relational
catalog is the authoritative view; originals stay in their storage; thumbnails are
derived and disposable. Entities from the specification that do not exist yet are
listed at the end.

## Entity relationship diagram (implemented)

```mermaid
erDiagram
    libraries ||--o{ storage_roots : "has"
    libraries ||--o{ assets : "contains"
    libraries ||--o{ jobs : "runs"
    libraries ||--o{ derivatives : "caches"
    assets ||--|{ asset_locations : "has copies"
    storage_roots ||--o{ asset_locations : "holds"
    storage_roots ||--o{ jobs : "scanned by"
    jobs ||--o{ job_issues : "reports"
    storage_roots ||--o{ excluded_files : "skips"
    libraries ||--o{ duplicate_ignores : "intended copies"
    assets ||--|| search_docs : "searched by"
    libraries ||--o{ exports : "exported"
    libraries ||--o{ imports : "imports into"
    storage_roots ||--o{ imports : "target"
    imports ||--o{ import_items : "journal"

    libraries {
        text id PK "UUIDv7"
        text name
        int trash_retention_days "1..3650, default 30"
        text created_at
    }
    storage_roots {
        text id PK
        text library_id FK
        text provider "filesystem"
        text location "canonical absolute path"
        text display_name
        text access_mode "read_only | read_write"
        text availability "online | offline | unknown"
        text last_scan_at
        text scan_filter "JSON include/exclude globs, NULL without rules (ADR 0024)"
        int auto_scan_minutes "5..10080, NULL: manual scans only (ADR 0026)"
    }
    assets {
        text id PK
        text library_id FK
        text kind "photo | raw | video"
        text format
        text capture_local "wall clock as recorded"
        text capture_offset "nullable"
        text capture_source "exif_original … cataloged"
        text capture_sort "keyset key"
        int width
        int height
        int orientation
        int duration_ms
        text camera_make
        text camera_model
        text lens_model
        real gps_latitude
        real gps_longitude
        text video_codec
        text audio_codec
        text title "from XMP/IPTC or sidecar"
        text description
        text creator
        text copyright
        text keywords "JSON array"
        int file_rating "-1 to 5 as in the file"
        int revision "optimistic concurrency"
        text trashed_at "nullable; in the trash since"
    }
    imports {
        text id PK
        text library_id FK
        text target_root_id FK "managed root"
        text source "read only"
        text layout "year_month | year_month_day | year | flat"
        text status "planning | planned | copying | finished | failed | discarded"
        text plan_job_id
        text copy_job_id
    }
    import_items {
        text import_id PK
        int seq PK "plan order"
        text id "staging name"
        text source_path
        text sha256
        text action "copy | duplicate | error"
        text target_path
        text state "planned | staged | published | committed | skipped | failed"
        text asset_id
    }
    exports {
        text id PK
        text library_id FK
        text job_id
        text parent "chosen folder"
        text folder "partial, then final name"
        text status "running | finished | failed | cancelled"
        int include_trashed
        int include_originals
    }
    search_docs {
        int id PK "rowid of the FTS5 index search_index"
        text asset_id UK
        text text "format, camera, lens, paths, tags, album names"
    }
    duplicate_ignores {
        text library_id PK
        text sha256 PK "content of the group"
        text created_at
    }
    excluded_files {
        text storage_root_id PK
        text relative_path PK
        int size_bytes
        int modified_at_ns
        text excluded_at
    }
    integrity_findings {
        int id PK
        text job_id FK
        text kind "catalog | offline | foreign_folder | missing | changed | damaged | unlisted"
        text storage_root_id
        text relative_path
        text asset_id
        text detail
        text suggestion
        text created_at
    }
    file_deletions {
        int id PK
        text library_id FK
        text asset_id "no FK: outlives the asset"
        text storage_root_id
        text relative_path
        int size_bytes
        int modified_at_ns
        text state "planned | deleted | gone | kept | failed"
        text message
        text created_at
        text finished_at
    }
    asset_locations {
        text id PK
        text asset_id FK
        text storage_root_id FK
        text relative_path "UNIQUE per root"
        text parent_path "folder tree"
        text collision_key "NFC + lowercase"
        int size_bytes
        int modified_at_ns
        text content_sha256
        text presence "present | missing"
        text last_seen_job
        int metadata_version
        text sidecar_path "XMP sidecar read with the file"
        int sidecar_size
        int sidecar_modified_ns
    }
    jobs {
        text id PK
        text kind "scan | import_plan | import | export (checked by the application)"
        text library_id FK
        text storage_root_id FK
        text status "queued … cancelled, interrupted, paused (ADR 0024)"
        int discovered
        int processed
        int added
        int updated
        int unchanged
        int missing
        int error_count
        int warning_count
    }
    job_issues {
        int id PK
        text job_id FK
        text severity "warning | error"
        text item
        text message
    }
    derivatives {
        text library_id FK
        text sha256
        text variant
        text status "ready | failed"
        text generator "tool versions"
        text error
    }
    audit_events {
        int id PK
        text at
        text action
        text subject
        text details
    }
```

## Key constraints and indexes

| Table | Constraint / index | Purpose |
| --- | --- | --- |
| `storage_roots` | `UNIQUE (library_id, provider, location)` | one root per folder and library (overlaps are refused by the use case) |
| `assets` | `assets_timeline (library_id, capture_local DESC, id DESC, kind, trashed_at)` | timeline pages by local capture time, keyset and day + offset (ADR 0011), trash filter from the index (ADR 0015) |
| `assets` | `assets_trashed (library_id, trashed_at) WHERE trashed_at IS NOT NULL` | trash view and retention purge |
| `asset_day_counts` | `PRIMARY KEY (library_id, day, kind)`, maintained by triggers on `assets` (media outside the trash) | timeline summary and totals without counting every asset |
| `asset_locations` | `UNIQUE (storage_root_id, relative_path)` | one location per file |
| `asset_locations` | `asset_locations_collision (storage_root_id, collision_key)` | detect case/Unicode collisions |
| `asset_locations` | `asset_locations_folder (storage_root_id, parent_path)` | folder tree and folder filter |
| `asset_locations` | `asset_locations_sha256 (content_sha256)` | thumbnails by content, later duplicates |
| `import_items` | `PRIMARY KEY (import_id, seq)`, `import_items_state (import_id, state, seq)`, `import_items_target (target_key) WHERE action = 'copy'` | journal in plan order; recovery; names reserved by unfinished imports (ADR 0016) |
| `album_items` | `PRIMARY KEY (album_id, asset_id)`, `album_items_position (album_id, position, asset_id)` | membership; pages in the album's manual order (ADR 0023) |
| `exports` | `exports_library (library_id, created_at DESC)`, `exports_status (status)` | recent exports; recovery removes unfinished export folders (ADR 0018) |
| `duplicate_ignores` | `PRIMARY KEY (library_id, sha256)` | groups marked as intended; groups themselves are computed from `asset_locations_sha256` (ADR 0017) |
| `search_docs` | `UNIQUE (asset_id)`; FTS5 `search_index` (trigram, diacritics removed) over `text` | text search; triggers on assets, locations, tags, albums keep it current (ADR 0020) |
| `excluded_files` | `PRIMARY KEY (storage_root_id, relative_path)` | files removed from the catalog that scans skip while unchanged (ADR 0015) |
| `file_deletions` | `file_deletions_planned (id) WHERE state = 'planned'` | journal of files deleted from managed folders; open rows closed at start (ADR 0028) |
| `integrity_findings` | `integrity_findings_job (job_id, kind, id)` | findings of read-only integrity checks, removed with their job (ADR 0029) |
| `jobs` | `jobs_active_root (storage_root_id, status)` | at most one active scan per root |
| all | `STRICT`, `CHECK` on enums and ranges | reject invalid states in the database |

## Migration strategy

- Numbered SQL migrations per database engine (`migrations/sqlite/NNNN_name.sql`),
  embedded into the binary (`sqlx::migrate!`) and applied when the catalog is opened.
- Released migrations are never edited; changes are new migrations, including data
  backfills (e.g. `parent_path` in 0002).
- Data that depends on extraction logic carries a version (`metadata_version`): a newer
  binary refreshes it during the next scan instead of a blocking migration.
- Before risky migrations (M1 onwards) the catalog is copied with `VACUUM INTO`; the
  copy is the rollback path. Downgrades are not supported: an older binary
  refuses a catalog with migrations it does not know (sqlx default).
- PostgreSQL (M6) gets its own migration set with parity tests against the same
  repository test suite.

## Planned entities (not implemented)

From the specification (section 5): Tenant/Household, User, Membership, Role (M5);
AssetComponent (Live Photo, RAW+JPEG pairs, M1/M3); Album, AlbumMembership,
SmartAlbumRule, Tag, Rating, Favorite (M1); EditRecipe, Revision, RenderedVariant (M2);
ImportSource, ImportedItem (M1/M4); TrashEntry (M1); StorageProvider with credentials
reference and capabilities (M4). `audit_events` records library/folder creation and scan start/end; there is no UI for
it yet.
