-- Manual order of the media in an album and a chosen cover (LIB-03.1, ADR 0023).
-- Positions are ascending; new media are appended. Existing media keep the order
-- in which they were added.
ALTER TABLE album_items ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
UPDATE album_items SET position = r.n
  FROM (SELECT album_id, asset_id,
               row_number() OVER (PARTITION BY album_id ORDER BY added_at, asset_id) AS n
          FROM album_items) AS r
 WHERE album_items.album_id = r.album_id AND album_items.asset_id = r.asset_id;
CREATE INDEX album_items_position ON album_items (album_id, position, asset_id);

-- The medium chosen as cover. Only meaningful while it is in the album and not
-- in the trash; otherwise the first medium in album order is the cover. Not a
-- foreign key: removing a medium from the catalog clears it explicitly.
ALTER TABLE albums ADD COLUMN cover_asset_id TEXT;
