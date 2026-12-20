-- XMP sidecars travel with imports (IMP-02, ADR 0052): the sidecar found next
-- to a source file, copied next to the imported file and read with it.
ALTER TABLE import_items ADD COLUMN sidecar_path TEXT;
