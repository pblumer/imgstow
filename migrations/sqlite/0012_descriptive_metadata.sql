-- Descriptive metadata from XMP, IPTC-IIM and XMP sidecars (LIB-04.1, ADR 0021).
-- These columns mirror what other programs wrote into the file or its sidecar.
-- They are refreshed whenever the file or the sidecar changes and are kept apart
-- from the catalog's own rating, flag and tags.

ALTER TABLE assets ADD COLUMN title TEXT;
ALTER TABLE assets ADD COLUMN description TEXT;
ALTER TABLE assets ADD COLUMN creator TEXT;
ALTER TABLE assets ADD COLUMN copyright TEXT;
-- JSON array of strings, NULL when the file has no keywords.
ALTER TABLE assets ADD COLUMN keywords TEXT CHECK (keywords IS NULL OR json_valid(keywords));
ALTER TABLE assets ADD COLUMN file_rating INTEGER CHECK (file_rating BETWEEN -1 AND 5);

-- The sidecar read together with a location, so that a changed, new or removed
-- sidecar is noticed by the next scan.
ALTER TABLE asset_locations ADD COLUMN sidecar_path TEXT;
ALTER TABLE asset_locations ADD COLUMN sidecar_size INTEGER CHECK (sidecar_size >= 0);
ALTER TABLE asset_locations ADD COLUMN sidecar_modified_ns INTEGER;

-- The search document gains title, description, creator and keywords.
DROP TRIGGER search_assets_update;
DROP VIEW search_text;

CREATE VIEW search_text AS
SELECT a.id AS asset_id,
       concat_ws(' ',
           a.format, a.camera_make, a.camera_model, a.lens_model,
           a.title, a.description, a.creator,
           (SELECT group_concat(k.value, ' ') FROM json_each(a.keywords) k),
           (SELECT group_concat(l.relative_path, ' ') FROM asset_locations l WHERE l.asset_id = a.id),
           (SELECT group_concat(t.path, ' ') FROM asset_tags at JOIN tags t ON t.id = at.tag_id
             WHERE at.asset_id = a.id),
           (SELECT group_concat(al.name, ' ') FROM album_items i JOIN albums al ON al.id = i.album_id
             WHERE i.asset_id = a.id)
       ) AS text
  FROM assets a;

CREATE TRIGGER search_assets_update
AFTER UPDATE OF format, camera_make, camera_model, lens_model, title, description, creator, keywords ON assets
BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = new.id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;

-- No refresh of existing documents is needed: the new columns are empty until
-- the next scan reads the metadata again (metadata version 2), and that update
-- fires the trigger above.
