-- Albums (LIB-03.1): virtual collections of assets. Album folders group albums
-- and other folders; albums hold assets. An asset can be in any number of
-- albums; files are never copied. Renames, moves and deletions go through
-- optimistic concurrency on albums.revision (CAT-06).
CREATE TABLE albums (
    id          TEXT PRIMARY KEY NOT NULL,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    parent_id   TEXT REFERENCES albums (id),
    kind        TEXT NOT NULL CHECK (kind IN ('album', 'folder')),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 800),
    name_key    TEXT NOT NULL,
    revision    INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
) STRICT;
-- Names are unique among siblings, case-insensitively (top level: parent '').
CREATE UNIQUE INDEX albums_sibling_name ON albums (library_id, coalesce(parent_id, ''), name_key);
CREATE INDEX albums_parent ON albums (parent_id);

CREATE TABLE album_items (
    album_id  TEXT NOT NULL REFERENCES albums (id),
    asset_id  TEXT NOT NULL REFERENCES assets (id),
    added_at  TEXT NOT NULL,
    PRIMARY KEY (album_id, asset_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX album_items_asset ON album_items (asset_id, album_id);
