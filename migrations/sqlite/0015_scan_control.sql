-- Scan control (LIB-01.4, ADR 0024): pause and resume, and filter rules per
-- folder.
--
-- Jobs gain the status 'paused'. SQLite cannot change a CHECK constraint, so
-- jobs and job_issues are rebuilt as in 0010.
CREATE TABLE jobs_new (
    id               TEXT PRIMARY KEY NOT NULL,
    kind             TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 32),
    library_id       TEXT NOT NULL REFERENCES libraries (id),
    storage_root_id  TEXT REFERENCES storage_roots (id),
    status           TEXT NOT NULL CHECK (status IN
                       ('queued', 'running', 'succeeded', 'completed_with_errors',
                        'failed', 'cancelled', 'interrupted', 'paused')),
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

-- Include and exclude patterns of a folder as JSON ({"include": [...],
-- "exclude": [...]}); NULL without rules.
ALTER TABLE storage_roots ADD COLUMN scan_filter TEXT;
