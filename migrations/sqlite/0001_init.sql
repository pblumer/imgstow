-- imgstow catalog schema, version 1 (SQLite).
--
-- Conventions:
-- * IDs are UUIDv7 strings (hyphenated, lowercase). They never encode paths or hashes.
-- * Timestamps are RFC 3339 strings in UTC, except file modification times, which are
--   stored as integer nanoseconds since the Unix epoch so that equality checks are exact.
-- * Enumerations are lowercase snake_case strings guarded by CHECK constraints.
-- * Rows describing originals are never deleted by scans; locations become 'missing'.
-- * Migrations are append-only. A released migration is never edited.

CREATE TABLE libraries (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    created_at  TEXT NOT NULL
) STRICT;

CREATE TABLE storage_roots (
    id            TEXT PRIMARY KEY NOT NULL,
    library_id    TEXT NOT NULL REFERENCES libraries (id),
    provider      TEXT NOT NULL CHECK (provider IN ('filesystem')),
    location      TEXT NOT NULL,
    display_name  TEXT NOT NULL,
    access_mode   TEXT NOT NULL CHECK (access_mode IN ('read_only', 'read_write')),
    availability  TEXT NOT NULL CHECK (availability IN ('unknown', 'online', 'offline')),
    created_at    TEXT NOT NULL,
    last_scan_at  TEXT,
    UNIQUE (library_id, provider, location)
) STRICT;

CREATE TABLE assets (
    id              TEXT PRIMARY KEY NOT NULL,
    library_id      TEXT NOT NULL REFERENCES libraries (id),
    kind            TEXT NOT NULL,
    format          TEXT NOT NULL,
    -- Wall-clock capture time 'YYYY-MM-DDTHH:MM:SS', its offset if known, its provenance
    -- and a UTC sort key (local time when the offset is unknown).
    capture_local   TEXT NOT NULL,
    capture_offset  TEXT,
    capture_source  TEXT NOT NULL,
    capture_sort    TEXT NOT NULL,
    -- Stored (sensor) dimensions; display dimensions are derived using the orientation.
    width           INTEGER CHECK (width IS NULL OR width > 0),
    height          INTEGER CHECK (height IS NULL OR height > 0),
    orientation     INTEGER CHECK (orientation IS NULL OR orientation BETWEEN 1 AND 8),
    duration_ms     INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    camera_make     TEXT,
    camera_model    TEXT,
    lens_model      TEXT,
    gps_latitude    REAL CHECK (gps_latitude IS NULL OR gps_latitude BETWEEN -90 AND 90),
    gps_longitude   REAL CHECK (gps_longitude IS NULL OR gps_longitude BETWEEN -180 AND 180),
    video_codec     TEXT,
    audio_codec     TEXT,
    -- Optimistic concurrency token, incremented on every change of the asset row.
    revision        INTEGER NOT NULL DEFAULT 1,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
) STRICT;

-- Timeline: keyset pagination on (capture_sort DESC, id DESC) per library.
CREATE INDEX assets_timeline ON assets (library_id, capture_sort DESC, id DESC);

CREATE TABLE asset_locations (
    id               TEXT PRIMARY KEY NOT NULL,
    asset_id         TEXT NOT NULL REFERENCES assets (id),
    storage_root_id  TEXT NOT NULL REFERENCES storage_roots (id),
    -- Exact relative path ('/'-separated, validated by the domain layer).
    relative_path    TEXT NOT NULL,
    -- NFC + lowercase form used to detect case/Unicode collisions.
    collision_key    TEXT NOT NULL,
    size_bytes       INTEGER NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns   INTEGER,
    content_sha256   TEXT NOT NULL CHECK (length(content_sha256) = 64),
    presence         TEXT NOT NULL CHECK (presence IN ('present', 'missing')),
    last_seen_job    TEXT,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    UNIQUE (storage_root_id, relative_path)
) STRICT;

CREATE INDEX asset_locations_asset ON asset_locations (asset_id);
CREATE INDEX asset_locations_collision ON asset_locations (storage_root_id, collision_key);
CREATE INDEX asset_locations_sha256 ON asset_locations (content_sha256);

CREATE TABLE jobs (
    id               TEXT PRIMARY KEY NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('scan')),
    library_id       TEXT NOT NULL REFERENCES libraries (id),
    storage_root_id  TEXT REFERENCES storage_roots (id),
    status           TEXT NOT NULL CHECK (status IN
                       ('queued', 'running', 'succeeded', 'completed_with_errors',
                        'failed', 'cancelled', 'interrupted')),
    discovered       INTEGER NOT NULL DEFAULT 0,
    processed        INTEGER NOT NULL DEFAULT 0,
    added            INTEGER NOT NULL DEFAULT 0,
    updated          INTEGER NOT NULL DEFAULT 0,
    unchanged        INTEGER NOT NULL DEFAULT 0,
    missing          INTEGER NOT NULL DEFAULT 0,
    error_count      INTEGER NOT NULL DEFAULT 0,
    warning_count    INTEGER NOT NULL DEFAULT 0,
    message          TEXT,
    created_at       TEXT NOT NULL,
    finished_at      TEXT
) STRICT;

CREATE INDEX jobs_library ON jobs (library_id, created_at DESC);
CREATE INDEX jobs_active_root ON jobs (storage_root_id, status);

CREATE TABLE job_issues (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id      TEXT NOT NULL REFERENCES jobs (id),
    severity    TEXT NOT NULL CHECK (severity IN ('warning', 'error')),
    item        TEXT NOT NULL,
    message     TEXT NOT NULL,
    created_at  TEXT NOT NULL
) STRICT;

CREATE INDEX job_issues_job ON job_issues (job_id, id);

-- Derivatives are keyed by content, not by asset: identical originals share a thumbnail.
-- Rows (and cached files) are disposable and can be regenerated at any time.
CREATE TABLE derivatives (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    variant     TEXT NOT NULL,
    status      TEXT NOT NULL CHECK (status IN ('ready', 'failed')),
    generator   TEXT NOT NULL,
    error       TEXT,
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (library_id, sha256, variant)
) STRICT;

-- Append-only record of actions that change the catalog.
CREATE TABLE audit_events (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    at       TEXT NOT NULL,
    action   TEXT NOT NULL,
    subject  TEXT NOT NULL,
    details  TEXT NOT NULL CHECK (json_valid(details))
) STRICT;

CREATE INDEX audit_events_subject ON audit_events (subject, id);
