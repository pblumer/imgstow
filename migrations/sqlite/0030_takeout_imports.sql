-- Google Takeout imports (IMP-03, ADR 0051). An import knows whether its
-- source is a Takeout export, where its media are read from (the Google
-- Photos folder, extracted by imgstow from archives or not), and keeps what
-- the JSON sidecar said about each planned medium.

ALTER TABLE imports ADD COLUMN source_kind TEXT NOT NULL DEFAULT 'folder'
    CHECK (source_kind IN ('folder', 'takeout'));
-- Folder the media are read from when it is not `source`.
ALTER TABLE imports ADD COLUMN media_root TEXT;
-- imgstow's extraction folder for archives; removed when the import is over.
ALTER TABLE imports ADD COLUMN extract_dir TEXT;
ALTER TABLE imports ADD COLUMN archives INTEGER NOT NULL DEFAULT 0 CHECK (archives >= 0);
-- Media in the Google Photos trash, left out.
ALTER TABLE imports ADD COLUMN takeout_trashed INTEGER NOT NULL DEFAULT 0 CHECK (takeout_trashed >= 0);

CREATE TABLE import_takeout (
    import_id      TEXT NOT NULL REFERENCES imports (id) ON DELETE CASCADE,
    seq            INTEGER NOT NULL,
    sidecar_state  TEXT NOT NULL CHECK (sidecar_state IN ('found', 'missing', 'ambiguous')),
    -- The sidecar used, or the candidates (one per line) when ambiguous.
    sidecar        TEXT,
    taken_at       INTEGER,
    latitude       REAL CHECK (latitude IS NULL OR latitude BETWEEN -90 AND 90),
    longitude      REAL CHECK (longitude IS NULL OR longitude BETWEEN -180 AND 180),
    description    TEXT,
    favorite       INTEGER NOT NULL DEFAULT 0 CHECK (favorite IN (0, 1)),
    album          TEXT,
    PRIMARY KEY (import_id, seq)
) STRICT, WITHOUT ROWID;
