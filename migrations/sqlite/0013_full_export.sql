-- Full export (LIB-04.4): an export may include a copy of every original.
ALTER TABLE exports
    ADD COLUMN include_originals INTEGER NOT NULL DEFAULT 0 CHECK (include_originals IN (0, 1));
