-- The timeline is ordered by the local (wall-clock) capture time so that each
-- capture day is one contiguous group (ADR 0011). `kind` is part of the index
-- so that day counts with a kind filter are answered from the index alone.
DROP INDEX assets_timeline;
CREATE INDEX assets_timeline ON assets (library_id, capture_local DESC, id DESC, kind);

-- Media per library, local capture day and kind, maintained by triggers. The
-- timeline summary and the total of a library are read from here instead of
-- counting up to a million rows on every request (PERF-01).
CREATE TABLE asset_day_counts (
    library_id  TEXT NOT NULL,
    day         TEXT NOT NULL,
    kind        TEXT NOT NULL,
    count       INTEGER NOT NULL CHECK (count >= 0),
    PRIMARY KEY (library_id, day, kind)
) STRICT, WITHOUT ROWID;

INSERT INTO asset_day_counts (library_id, day, kind, count)
SELECT library_id, substr(capture_local, 1, 10), kind, COUNT(*)
  FROM assets GROUP BY library_id, substr(capture_local, 1, 10), kind;

CREATE TRIGGER asset_day_counts_insert AFTER INSERT ON assets
BEGIN
    INSERT INTO asset_day_counts (library_id, day, kind, count)
    VALUES (NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1)
    ON CONFLICT (library_id, day, kind) DO UPDATE SET count = count + 1;
END;

CREATE TRIGGER asset_day_counts_delete AFTER DELETE ON assets
BEGIN
    UPDATE asset_day_counts SET count = count - 1
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind;
    DELETE FROM asset_day_counts
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind
       AND count = 0;
END;

CREATE TRIGGER asset_day_counts_update AFTER UPDATE OF library_id, capture_local, kind ON assets
WHEN OLD.library_id IS NOT NEW.library_id
  OR substr(OLD.capture_local, 1, 10) IS NOT substr(NEW.capture_local, 1, 10)
  OR OLD.kind IS NOT NEW.kind
BEGIN
    UPDATE asset_day_counts SET count = count - 1
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind;
    DELETE FROM asset_day_counts
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind
       AND count = 0;
    INSERT INTO asset_day_counts (library_id, day, kind, count)
    VALUES (NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1)
    ON CONFLICT (library_id, day, kind) DO UPDATE SET count = count + 1;
END;
