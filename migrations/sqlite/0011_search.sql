-- Text search (LIB-03.3, ADR 0020). One search document per asset holds its
-- format, camera, lens, every file path (folder and file names), tag paths and
-- album names; an FTS5 trigram index over it finds any substring of three or
-- more characters, case- and accent-insensitively. Triggers keep it current.

CREATE TABLE search_docs (
    id        INTEGER PRIMARY KEY,
    asset_id  TEXT NOT NULL UNIQUE,
    text      TEXT NOT NULL
) STRICT;

CREATE VIRTUAL TABLE search_index USING fts5(
    text,
    content = 'search_docs',
    content_rowid = 'id',
    tokenize = 'trigram remove_diacritics 1'
);

-- The external-content index follows search_docs.
CREATE TRIGGER search_docs_insert AFTER INSERT ON search_docs BEGIN
    INSERT INTO search_index (rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER search_docs_delete AFTER DELETE ON search_docs BEGIN
    INSERT INTO search_index (search_index, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER search_docs_update AFTER UPDATE OF text ON search_docs BEGIN
    INSERT INTO search_index (search_index, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO search_index (rowid, text) VALUES (new.id, new.text);
END;

-- The searchable text of every asset (filtered by asset_id, SQLite evaluates
-- it for that asset only).
CREATE VIEW search_text AS
SELECT a.id AS asset_id,
       concat_ws(' ',
           a.format, a.camera_make, a.camera_model, a.lens_model,
           (SELECT group_concat(l.relative_path, ' ') FROM asset_locations l WHERE l.asset_id = a.id),
           (SELECT group_concat(t.path, ' ') FROM asset_tags at JOIN tags t ON t.id = at.tag_id
             WHERE at.asset_id = a.id),
           (SELECT group_concat(al.name, ' ') FROM album_items i JOIN albums al ON al.id = i.album_id
             WHERE i.asset_id = a.id)
       ) AS text
  FROM assets a;

-- Refreshes are written as upserts that only change the row when the text
-- differs (an unchanged text does not touch the index).

-- No trigger on INSERT INTO assets: an asset is always inserted together with
-- its first location in one transaction (insert_asset_rows), and the location
-- trigger below writes the document once, with the path. A trigger here too
-- would write it twice (insert, then delete and insert in the index), which
-- cost about a third of the first scan.
CREATE TRIGGER search_assets_update AFTER UPDATE OF format, camera_make, camera_model, lens_model ON assets BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = new.id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_assets_delete AFTER DELETE ON assets BEGIN
    DELETE FROM search_docs WHERE asset_id = old.id;
END;

CREATE TRIGGER search_locations_insert AFTER INSERT ON asset_locations BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = new.asset_id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_locations_update AFTER UPDATE OF relative_path, asset_id ON asset_locations BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text
     WHERE asset_id IN (old.asset_id, new.asset_id)
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_locations_delete AFTER DELETE ON asset_locations BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = old.asset_id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;

CREATE TRIGGER search_tags_insert AFTER INSERT ON asset_tags BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = new.asset_id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_tags_delete AFTER DELETE ON asset_tags BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = old.asset_id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_tag_rename AFTER UPDATE OF path ON tags BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text
     WHERE asset_id IN (SELECT asset_id FROM asset_tags WHERE tag_id = new.id)
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;

CREATE TRIGGER search_album_items_insert AFTER INSERT ON album_items BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = new.asset_id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_album_items_delete AFTER DELETE ON album_items BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text WHERE asset_id = old.asset_id
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;
CREATE TRIGGER search_album_rename AFTER UPDATE OF name ON albums BEGIN
    INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text
     WHERE asset_id IN (SELECT asset_id FROM album_items WHERE album_id = new.id)
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text WHERE text IS NOT excluded.text;
END;

-- Existing catalogs: one document per asset.
INSERT INTO search_docs (asset_id, text) SELECT asset_id, text FROM search_text;
