-- Similar photos (LIB-03.5, ADR 0039). A perceptual hash per content and
-- library, computed in the background from the thumbnail. A content that
-- cannot be hashed keeps the reason, so it is not tried again until the
-- generator changes. Rows are disposable and can be recomputed at any time.
CREATE TABLE perceptual_hashes (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    -- dHash, 64 bits stored as a signed integer.
    dhash       INTEGER,
    error       TEXT,
    generator   TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    CHECK ((dhash IS NULL) <> (error IS NULL)),
    PRIMARY KEY (library_id, sha256)
) STRICT, WITHOUT ROWID;

-- Contents the user has looked at in a group of similar photos and kept as
-- they are. A group is shown again when a content that is not marked joins it.
CREATE TABLE similar_ignores (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    PRIMARY KEY (library_id, sha256)
) STRICT, WITHOUT ROWID;
