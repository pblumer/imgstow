-- Transfers (STO-03, ADR 0049): media copied or moved to other storage with a
-- journal per medium, like imports (ADR 0030). A copy adds a location to the
-- same asset; a move removes the source location only after the copy is in
-- the catalog and the source file still matches it.
CREATE TABLE transfers (
    id              TEXT PRIMARY KEY NOT NULL,
    library_id      TEXT NOT NULL REFERENCES libraries (id),
    target_root_id  TEXT NOT NULL REFERENCES storage_roots (id),
    mode            TEXT NOT NULL CHECK (mode IN ('copy', 'move')),
    status          TEXT NOT NULL CHECK (status IN ('planned', 'copying', 'finished', 'discarded')),
    copy_job_id     TEXT,
    message         TEXT,
    -- Selected media that were on the target already, or had no readable copy.
    already_there   INTEGER NOT NULL DEFAULT 0 CHECK (already_there >= 0),
    unavailable     INTEGER NOT NULL DEFAULT 0 CHECK (unavailable >= 0),
    created_at      TEXT NOT NULL
) STRICT;

CREATE INDEX transfers_library ON transfers (library_id, created_at);

CREATE TABLE transfer_items (
    transfer_id         TEXT NOT NULL REFERENCES transfers (id) ON DELETE CASCADE,
    seq                 INTEGER NOT NULL,
    -- Name of the staging file; unique across transfers and imports (a UUID).
    id                  TEXT NOT NULL UNIQUE,
    -- No foreign keys: a medium or location may be purged meanwhile, which the
    -- copy notices and skips.
    asset_id            TEXT NOT NULL,
    source_location_id  TEXT NOT NULL,
    source_root_id      TEXT NOT NULL,
    source_path         TEXT NOT NULL,
    source_sidecar      TEXT,
    size_bytes          INTEGER NOT NULL CHECK (size_bytes >= 0),
    sha256              TEXT NOT NULL CHECK (length(sha256) = 64),
    target_path         TEXT NOT NULL,
    target_key          TEXT NOT NULL,
    state               TEXT NOT NULL CHECK (state IN
                          ('planned', 'staged', 'published', 'committed', 'cleaned', 'kept', 'skipped', 'failed')),
    message             TEXT,
    PRIMARY KEY (transfer_id, seq)
) STRICT;

CREATE INDEX transfer_items_state ON transfer_items (transfer_id, state, seq);
-- Target names reserved by transfers that are not finished yet.
CREATE INDEX transfer_items_target ON transfer_items (target_key);

-- When a location's bytes were last checked against its SHA-256.
ALTER TABLE asset_locations ADD COLUMN verified_at TEXT;
