-- Live Photos and Motion Photos (MED-01.3, ADR 0045).
--
-- The video of a Live Photo stays its own asset with its own file, but points
-- to its photo and is left out of every listing; it is played from the
-- photo. Pairs are found again after every scan and import.
ALTER TABLE assets ADD COLUMN paired_photo_id TEXT REFERENCES assets (id);
CREATE INDEX assets_paired_photo ON assets (paired_photo_id) WHERE paired_photo_id IS NOT NULL;

-- Length in bytes of the MP4 appended to a Motion Photo (a JPEG), checked
-- when read.
ALTER TABLE assets ADD COLUMN motion_video_bytes INTEGER CHECK (motion_video_bytes IS NULL OR motion_video_bytes > 0);

-- Day counts cover what the timeline shows: media outside the trash that are
-- not the video of a Live Photo.
DROP TRIGGER asset_day_counts_insert;
DROP TRIGGER asset_day_counts_delete;
DROP TRIGGER asset_day_counts_update;

CREATE TRIGGER asset_day_counts_insert AFTER INSERT ON assets
WHEN NEW.trashed_at IS NULL AND NEW.paired_photo_id IS NULL
BEGIN
    INSERT INTO asset_day_counts (library_id, day, kind, count)
    VALUES (NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1)
    ON CONFLICT (library_id, day, kind) DO UPDATE SET count = count + 1;
END;

CREATE TRIGGER asset_day_counts_delete AFTER DELETE ON assets
WHEN OLD.trashed_at IS NULL AND OLD.paired_photo_id IS NULL
BEGIN
    UPDATE asset_day_counts SET count = count - 1
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind;
    DELETE FROM asset_day_counts
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind
       AND count = 0;
END;

CREATE TRIGGER asset_day_counts_update
AFTER UPDATE OF library_id, capture_local, kind, trashed_at, paired_photo_id ON assets
WHEN OLD.library_id IS NOT NEW.library_id
  OR substr(OLD.capture_local, 1, 10) IS NOT substr(NEW.capture_local, 1, 10)
  OR OLD.kind IS NOT NEW.kind
  OR (OLD.trashed_at IS NULL AND OLD.paired_photo_id IS NULL)
     IS NOT (NEW.trashed_at IS NULL AND NEW.paired_photo_id IS NULL)
BEGIN
    UPDATE asset_day_counts SET count = count - 1
     WHERE OLD.trashed_at IS NULL AND OLD.paired_photo_id IS NULL
       AND library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind;
    DELETE FROM asset_day_counts
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind
       AND count = 0;
    INSERT INTO asset_day_counts (library_id, day, kind, count)
    SELECT NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1
     WHERE NEW.trashed_at IS NULL AND NEW.paired_photo_id IS NULL
    ON CONFLICT (library_id, day, kind) DO UPDATE SET count = count + 1;
END;
