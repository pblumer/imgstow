-- Offline copies (STO-03, ADR 0050): media and albums kept available while
-- their storage is unreachable. Pins say what is wanted; offline_copies says
-- which originals are in the offline store, keyed by content (SHA-256), so a
-- medium with several copies, or in several libraries, is stored once.

CREATE TABLE offline_pinned_assets (
    asset_id    TEXT PRIMARY KEY NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    pinned_at   TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX offline_pinned_assets_library ON offline_pinned_assets (library_id);

CREATE TABLE offline_pinned_albums (
    album_id    TEXT PRIMARY KEY NOT NULL REFERENCES albums (id) ON DELETE CASCADE,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    pinned_at   TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX offline_pinned_albums_library ON offline_pinned_albums (library_id);

CREATE TABLE offline_copies (
    sha256      TEXT PRIMARY KEY NOT NULL CHECK (length(sha256) = 64),
    size_bytes  INTEGER NOT NULL CHECK (size_bytes >= 0),
    stored_at   TEXT NOT NULL
) STRICT, WITHOUT ROWID;
