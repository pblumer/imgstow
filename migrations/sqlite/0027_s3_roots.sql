-- no-transaction
-- S3 and S3-compatible storage roots (STO-02, ADR 0047). SQLite cannot change
-- the provider CHECK, so storage_roots is rebuilt. Other tables reference it,
-- so the rebuild follows SQLite's procedure: foreign keys off outside the
-- transaction, rebuild, check, commit, foreign keys on again.
PRAGMA foreign_keys = OFF;

BEGIN;

CREATE TABLE storage_roots_new (
    id                TEXT PRIMARY KEY NOT NULL,
    library_id        TEXT NOT NULL REFERENCES libraries (id),
    provider          TEXT NOT NULL CHECK (provider IN ('filesystem', 's3')),
    location          TEXT NOT NULL,
    display_name      TEXT NOT NULL,
    access_mode       TEXT NOT NULL CHECK (access_mode IN ('read_only', 'read_write')),
    availability      TEXT NOT NULL CHECK (availability IN ('unknown', 'online', 'offline')),
    created_at        TEXT NOT NULL,
    last_scan_at      TEXT,
    scan_filter       TEXT,
    auto_scan_minutes INTEGER
        CHECK (auto_scan_minutes IS NULL OR auto_scan_minutes BETWEEN 5 AND 10080),
    -- Endpoint, region, bucket, prefix, addressing and credential id of an S3
    -- root as JSON; NULL for folders. Never a secret.
    connection        TEXT,
    CHECK ((provider = 's3') = (connection IS NOT NULL)),
    UNIQUE (library_id, provider, location)
) STRICT;

INSERT INTO storage_roots_new
    (id, library_id, provider, location, display_name, access_mode, availability, created_at,
     last_scan_at, scan_filter, auto_scan_minutes)
SELECT id, library_id, provider, location, display_name, access_mode, availability, created_at,
       last_scan_at, scan_filter, auto_scan_minutes
  FROM storage_roots;

DROP TABLE storage_roots;
ALTER TABLE storage_roots_new RENAME TO storage_roots;

PRAGMA foreign_key_check;

COMMIT;

PRAGMA foreign_keys = ON;
