-- Managed folders and the import journal (LIB-01.2, IMP-01, CAT-05, ADR 0016).
--
-- A managed folder is a storage root with access_mode 'read_write' that only
-- imgstow writes to. An import copies files from a source folder into it in two
-- durable stages: a plan (dry run) and the copy. Every file of an import is a
-- row in import_items that moves through the journal states
--   planned -> staged -> published -> committed
-- (or skipped / failed). Recovery after a crash continues from the recorded
-- state; nothing is shown in the library before its file is verified.

-- Jobs gain the import kinds. SQLite cannot change a CHECK constraint, so the
-- table is rebuilt. job_issues refers to jobs and is rebuilt with it (pointing
-- at the new table first), so that no row ever refers to a dropped table and
-- foreign keys stay enforced throughout the migration's transaction.
CREATE TABLE jobs_new (
    id               TEXT PRIMARY KEY NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('scan', 'import_plan', 'import')),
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

CREATE TABLE imports (
    id              TEXT PRIMARY KEY NOT NULL,
    library_id      TEXT NOT NULL REFERENCES libraries (id),
    target_root_id  TEXT NOT NULL REFERENCES storage_roots (id),
    -- Canonical absolute path of the source folder; only ever read.
    source          TEXT NOT NULL,
    layout          TEXT NOT NULL CHECK (layout IN ('year_month', 'year_month_day', 'year', 'flat')),
    status          TEXT NOT NULL CHECK (status IN
                      ('planning', 'planned', 'copying', 'finished', 'failed', 'discarded')),
    plan_job_id     TEXT,
    copy_job_id     TEXT,
    message         TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
) STRICT;

CREATE INDEX imports_library ON imports (library_id, created_at DESC);

CREATE TABLE import_items (
    import_id       TEXT NOT NULL REFERENCES imports (id) ON DELETE CASCADE,
    seq             INTEGER NOT NULL,
    -- Name of the staging file (<id>.part); unique across imports.
    id              TEXT NOT NULL UNIQUE,
    source_path     TEXT NOT NULL,
    format          TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns  INTEGER,
    sha256          TEXT,
    capture_local   TEXT,
    action          TEXT NOT NULL CHECK (action IN ('copy', 'duplicate', 'error')),
    duplicate_of    TEXT,
    target_path     TEXT,
    target_key      TEXT,
    renamed         INTEGER NOT NULL DEFAULT 0 CHECK (renamed IN (0, 1)),
    state           TEXT NOT NULL CHECK (state IN
                      ('planned', 'staged', 'published', 'committed', 'skipped', 'failed')),
    message         TEXT,
    asset_id        TEXT,
    PRIMARY KEY (import_id, seq),
    CHECK (action <> 'copy' OR (target_path IS NOT NULL AND target_key IS NOT NULL AND sha256 IS NOT NULL))
) STRICT;

CREATE INDEX import_items_state ON import_items (import_id, state, seq);
-- Target names reserved by imports that are not finished yet (collision check).
CREATE INDEX import_items_target ON import_items (target_key) WHERE action = 'copy';
