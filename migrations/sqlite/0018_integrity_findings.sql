-- Integrity report (OPS-01.3, ADR 0029): what an integrity check found, with a
-- safe suggestion each. The check never changes files or the catalog.
CREATE TABLE integrity_findings (
    id               INTEGER PRIMARY KEY,
    job_id           TEXT NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    kind             TEXT NOT NULL CHECK (kind IN
                       ('catalog', 'offline', 'foreign_folder', 'missing', 'changed', 'damaged', 'unlisted')),
    storage_root_id  TEXT,
    relative_path    TEXT,
    asset_id         TEXT,
    detail           TEXT NOT NULL,
    suggestion       TEXT NOT NULL,
    created_at       TEXT NOT NULL
) STRICT;

CREATE INDEX integrity_findings_job ON integrity_findings (job_id, kind, id);
