-- Exports of converted videos (VID-01.2, ADR 0044) share the exports table
-- with metadata and photo exports. SQLite cannot change a CHECK constraint,
-- so exports is rebuilt as in 0015; the kind is checked by the application.
CREATE TABLE exports_new (
    id                TEXT PRIMARY KEY NOT NULL,
    library_id        TEXT NOT NULL REFERENCES libraries (id),
    -- No foreign key: jobs may be rebuilt again (see 0010).
    job_id            TEXT NOT NULL,
    parent            TEXT NOT NULL,
    folder            TEXT NOT NULL,
    status            TEXT NOT NULL CHECK (status IN ('running', 'finished', 'failed', 'cancelled')),
    include_trashed   INTEGER NOT NULL CHECK (include_trashed IN (0, 1)),
    assets            INTEGER NOT NULL DEFAULT 0 CHECK (assets >= 0),
    files             INTEGER NOT NULL DEFAULT 0 CHECK (files >= 0),
    bytes             INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    message           TEXT,
    created_at        TEXT NOT NULL,
    finished_at       TEXT,
    include_originals INTEGER NOT NULL DEFAULT 0 CHECK (include_originals IN (0, 1)),
    kind              TEXT NOT NULL DEFAULT 'metadata' CHECK (kind IN ('metadata', 'photos', 'videos'))
) STRICT;

INSERT INTO exports_new
    (id, library_id, job_id, parent, folder, status, include_trashed, assets, files, bytes,
     message, created_at, finished_at, include_originals, kind)
SELECT id, library_id, job_id, parent, folder, status, include_trashed, assets, files, bytes,
       message, created_at, finished_at, include_originals, kind
  FROM exports;

DROP TABLE exports;
ALTER TABLE exports_new RENAME TO exports;
CREATE INDEX exports_library ON exports (library_id, created_at DESC);
CREATE INDEX exports_status ON exports (status);
