-- Edit presets (EDIT-01, ADR 0037): named recipes without geometry that can be
-- applied to many photos. They belong to the catalog, not to one library.
CREATE TABLE edit_presets (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    name_key    TEXT NOT NULL UNIQUE,
    -- The recipe as JSON (imgstow_domain::edit::EditRecipe), geometry neutral.
    recipe      TEXT NOT NULL,
    -- Optimistic concurrency token, incremented on every change.
    revision    INTEGER NOT NULL DEFAULT 1,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
) STRICT;
