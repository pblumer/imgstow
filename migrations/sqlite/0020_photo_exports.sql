-- Exports of edited photos (EDIT-01, ADR 0035) share the exports table with
-- metadata exports: same folder handling, history and crash recovery.
ALTER TABLE exports
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'metadata' CHECK (kind IN ('metadata', 'photos'));
