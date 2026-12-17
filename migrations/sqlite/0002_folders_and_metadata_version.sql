-- Folder navigation and re-reading metadata after extractor improvements.

-- Folder of each file relative to its storage root ('' at the top level).
-- Backfill: rtrim with the set of all non-slash characters of the path strips
-- the file name up to the last '/', the outer rtrim removes that slash.
ALTER TABLE asset_locations ADD COLUMN parent_path TEXT NOT NULL DEFAULT '';
UPDATE asset_locations
   SET parent_path = rtrim(rtrim(relative_path, replace(relative_path, '/', '')), '/');
CREATE INDEX asset_locations_folder ON asset_locations (storage_root_id, parent_path);

-- Version of the metadata extraction that produced the asset's metadata from
-- this location. A scan re-reads metadata of unchanged files whose version is
-- older than the current one (0 = before versioning).
ALTER TABLE asset_locations ADD COLUMN metadata_version INTEGER NOT NULL DEFAULT 0
    CHECK (metadata_version >= 0);
