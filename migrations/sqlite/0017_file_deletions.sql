-- Journal of files deleted from managed folders (LIB-03.6, CAT-05, ADR 0028).
-- A row is written as 'planned' before the file is touched and closed with
-- the outcome afterwards; rows still 'planned' at start were interrupted.
CREATE TABLE file_deletions (
    id               INTEGER PRIMARY KEY,
    library_id       TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    -- No foreign keys: the asset is removed from the catalog afterwards, and
    -- the journal outlives it.
    asset_id         TEXT NOT NULL,
    storage_root_id  TEXT NOT NULL,
    relative_path    TEXT NOT NULL,
    size_bytes       INTEGER NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns   INTEGER,
    state            TEXT NOT NULL CHECK (state IN ('planned', 'deleted', 'gone', 'kept', 'failed')),
    message          TEXT,
    created_at       TEXT NOT NULL,
    finished_at      TEXT
) STRICT;

CREATE INDEX file_deletions_planned ON file_deletions (id) WHERE state = 'planned';
