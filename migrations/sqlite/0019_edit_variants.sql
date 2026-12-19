-- Edit variants and their revisions (EDIT-01, CAT-06, ADR 0034). An asset can
-- have several named variants; each keeps a numbered history of recipes. `head`
-- is the revision in effect (0 = unedited); undo and redo move it, saving a new
-- recipe drops the revisions above it. Originals are never touched.
CREATE TABLE edit_variants (
    id          TEXT PRIMARY KEY NOT NULL,
    asset_id    TEXT NOT NULL REFERENCES assets (id),
    name        TEXT NOT NULL,
    name_key    TEXT NOT NULL,
    head        INTEGER NOT NULL CHECK (head >= 0),
    latest      INTEGER NOT NULL CHECK (latest >= head),
    -- 1 when the recipe at `head` changes the picture (smart album "edited").
    edited      INTEGER NOT NULL CHECK (edited IN (0, 1)),
    -- Optimistic concurrency token, incremented on every change.
    revision    INTEGER NOT NULL DEFAULT 1,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    UNIQUE (asset_id, name_key)
) STRICT;

CREATE INDEX edit_variants_edited ON edit_variants (edited, asset_id);

CREATE TABLE edit_revisions (
    variant_id  TEXT NOT NULL REFERENCES edit_variants (id),
    number      INTEGER NOT NULL CHECK (number >= 1),
    -- The recipe as JSON (imgstow_domain::edit::EditRecipe).
    recipe      TEXT NOT NULL,
    edited      INTEGER NOT NULL CHECK (edited IN (0, 1)),
    created_at  TEXT NOT NULL,
    PRIMARY KEY (variant_id, number)
) STRICT, WITHOUT ROWID;
