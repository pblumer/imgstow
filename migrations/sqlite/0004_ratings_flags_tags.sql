-- Virtual organisation (LIB-03.2): star rating, favourite, pick/reject flag and
-- hierarchical tags. Changes go through optimistic concurrency on
-- assets.revision (CAT-06). Personal ratings per user follow with accounts.
ALTER TABLE assets ADD COLUMN rating INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5);
ALTER TABLE assets ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0 CHECK (favorite IN (0, 1));
ALTER TABLE assets ADD COLUMN flag TEXT NOT NULL DEFAULT 'none' CHECK (flag IN ('none', 'pick', 'reject'));

-- One row per tag path in a library; `key` is the lowercase path (identity),
-- `path` the spelling used when the tag was created. Parents are implied by the
-- path and need no row of their own.
CREATE TABLE tags (
    id          TEXT PRIMARY KEY NOT NULL,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    path        TEXT NOT NULL CHECK (length(path) BETWEEN 1 AND 1200),
    key         TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    UNIQUE (library_id, key)
) STRICT;

CREATE TABLE asset_tags (
    asset_id  TEXT NOT NULL REFERENCES assets (id),
    tag_id    TEXT NOT NULL REFERENCES tags (id),
    PRIMARY KEY (asset_id, tag_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX asset_tags_tag ON asset_tags (tag_id, asset_id);
