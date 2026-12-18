-- Bit-identical duplicates (LIB-03.5, ADR 0017). Groups are computed from
-- asset_locations.content_sha256; only the user's decision to keep a group as
-- it is ("not a problem") is stored.
CREATE TABLE duplicate_ignores (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    PRIMARY KEY (library_id, sha256)
) STRICT, WITHOUT ROWID;
