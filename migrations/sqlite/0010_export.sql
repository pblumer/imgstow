-- Metadata-only export (LIB-04.4, LIB-04.2; ADR 0018).
--
-- Jobs gain the kind 'export'. The kind is no longer listed in a CHECK
-- constraint: every new kind would need another rebuild of jobs and
-- job_issues. The application reads kinds strictly and treats an unknown
-- kind as a corrupt row. The rebuild follows 0008 (job_issues with it, so
-- foreign keys stay enforced inside the migration's transaction).
CREATE TABLE jobs_new (
    id               TEXT PRIMARY KEY NOT NULL,
    kind             TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 32),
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

INSERT INTO jobs_new
    (id, kind, library_id, storage_root_id, status, discovered, processed, added, updated,
     unchanged, missing, error_count, warning_count, message, created_at, finished_at)
SELECT id, kind, library_id, storage_root_id, status, discovered, processed, added, updated,
       unchanged, missing, error_count, warning_count, message, created_at, finished_at
  FROM jobs;

CREATE TABLE job_issues_new (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id      TEXT NOT NULL REFERENCES jobs_new (id),
    severity    TEXT NOT NULL CHECK (severity IN ('warning', 'error')),
    item        TEXT NOT NULL,
    message     TEXT NOT NULL,
    created_at  TEXT NOT NULL
) STRICT;

INSERT INTO job_issues_new (id, job_id, severity, item, message, created_at)
SELECT id, job_id, severity, item, message, created_at FROM job_issues;

DROP TABLE job_issues;
DROP TABLE jobs;
-- Renaming also rewrites the reference in job_issues_new to "jobs".
ALTER TABLE jobs_new RENAME TO jobs;
ALTER TABLE job_issues_new RENAME TO job_issues;
CREATE INDEX jobs_library ON jobs (library_id, created_at DESC);
CREATE INDEX jobs_active_root ON jobs (storage_root_id, status);
CREATE INDEX job_issues_job ON job_issues (job_id, id);


-- One row per export: where it is written and how far it got. The export is
-- written into a hidden '.partial' folder inside `parent` and renamed to
-- `folder` when complete; an interrupted export's partial folder is removed
-- at the next start.
CREATE TABLE exports (
    id               TEXT PRIMARY KEY NOT NULL,
    library_id       TEXT NOT NULL REFERENCES libraries (id),
    -- No foreign key: jobs may be rebuilt again (see above).
    job_id           TEXT NOT NULL,
    -- Canonical absolute path of the folder chosen for the export.
    parent           TEXT NOT NULL,
    -- Name of the export folder inside parent (final name once finished).
    folder           TEXT NOT NULL,
    status           TEXT NOT NULL CHECK (status IN ('running', 'finished', 'failed', 'cancelled')),
    include_trashed  INTEGER NOT NULL CHECK (include_trashed IN (0, 1)),
    assets           INTEGER NOT NULL DEFAULT 0 CHECK (assets >= 0),
    files            INTEGER NOT NULL DEFAULT 0 CHECK (files >= 0),
    bytes            INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    message          TEXT,
    created_at       TEXT NOT NULL,
    finished_at      TEXT
) STRICT;
CREATE INDEX exports_library ON exports (library_id, created_at DESC);
CREATE INDEX exports_status ON exports (status);
