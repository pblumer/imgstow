-- XMP sidecars next to files in managed folders (LIB-04.2/04.3, ADR 0038).
-- `xmp_revision` is the asset revision whose marks were last merged into the
-- sidecar (or found to need none); a location whose asset has another revision
-- is due. `xmp_error` says why the last attempt left the sidecar unchanged.
ALTER TABLE asset_locations ADD COLUMN xmp_revision INTEGER;
ALTER TABLE asset_locations ADD COLUMN xmp_error TEXT;
