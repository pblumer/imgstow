-- Smart albums (LIB-03.2): named, parameterized rules whose media are found on
-- every view. The rule is a JSON document with a fixed set of typed criteria
-- (validated by the application layer); it is never executed as SQL. Changes go
-- through optimistic concurrency on smart_albums.revision (CAT-06).
CREATE TABLE smart_albums (
    id          TEXT PRIMARY KEY NOT NULL,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 800),
    name_key    TEXT NOT NULL,
    rule        TEXT NOT NULL CHECK (json_valid(rule)),
    revision    INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
) STRICT;
-- Names are unique per library, case-insensitively.
CREATE UNIQUE INDEX smart_albums_name ON smart_albums (library_id, name_key);

-- Rule criteria and the value lists offered for them (facets).
CREATE INDEX assets_camera ON assets (library_id, camera_model, camera_make);
CREATE INDEX assets_lens ON assets (library_id, lens_model);
CREATE INDEX assets_format ON assets (library_id, format);
-- Copies that cannot be read: found without scanning every location.
CREATE INDEX asset_locations_missing ON asset_locations (asset_id) WHERE presence = 'missing';
-- Media with a present copy on given storage roots, read from the index alone.
CREATE INDEX asset_locations_root_assets ON asset_locations (storage_root_id, presence, asset_id);
