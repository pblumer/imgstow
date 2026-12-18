-- Trash (LIB-03.6). Moving media to the trash hides them from every view;
-- restoring shows them again. After the retention period of the library, or on
-- request, trashed media are removed from the catalog. Files are never touched:
-- all storage roots are referenced read-only folders so far. A removed file is
-- remembered in excluded_files so that the next scan does not catalog it again
-- while it stays unchanged (same size and modification time).
ALTER TABLE assets ADD COLUMN trashed_at TEXT;
ALTER TABLE libraries ADD COLUMN trash_retention_days INTEGER NOT NULL DEFAULT 30
    CHECK (trash_retention_days BETWEEN 1 AND 3650);

-- The timeline index also carries the trash state, so that hiding trashed media
-- does not need the table row where the index alone answered before.
DROP INDEX assets_timeline;
CREATE INDEX assets_timeline ON assets (library_id, capture_local DESC, id DESC, kind, trashed_at);
CREATE INDEX assets_trashed ON assets (library_id, trashed_at) WHERE trashed_at IS NOT NULL;

CREATE TABLE excluded_files (
    storage_root_id  TEXT NOT NULL REFERENCES storage_roots (id),
    relative_path    TEXT NOT NULL,
    size_bytes       INTEGER NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns   INTEGER,
    excluded_at      TEXT NOT NULL,
    PRIMARY KEY (storage_root_id, relative_path)
) STRICT, WITHOUT ROWID;

-- Day counts cover media outside the trash only.
DROP TRIGGER asset_day_counts_insert;
DROP TRIGGER asset_day_counts_delete;
DROP TRIGGER asset_day_counts_update;

CREATE TRIGGER asset_day_counts_insert AFTER INSERT ON assets
WHEN NEW.trashed_at IS NULL
BEGIN
    INSERT INTO asset_day_counts (library_id, day, kind, count)
    VALUES (NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1)
    ON CONFLICT (library_id, day, kind) DO UPDATE SET count = count + 1;
END;

CREATE TRIGGER asset_day_counts_delete AFTER DELETE ON assets
WHEN OLD.trashed_at IS NULL
BEGIN
    UPDATE asset_day_counts SET count = count - 1
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind;
    DELETE FROM asset_day_counts
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind
       AND count = 0;
END;

CREATE TRIGGER asset_day_counts_update AFTER UPDATE OF library_id, capture_local, kind, trashed_at ON assets
WHEN OLD.library_id IS NOT NEW.library_id
  OR substr(OLD.capture_local, 1, 10) IS NOT substr(NEW.capture_local, 1, 10)
  OR OLD.kind IS NOT NEW.kind
  OR (OLD.trashed_at IS NULL) IS NOT (NEW.trashed_at IS NULL)
BEGIN
    UPDATE asset_day_counts SET count = count - 1
     WHERE OLD.trashed_at IS NULL
       AND library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind;
    DELETE FROM asset_day_counts
     WHERE library_id = OLD.library_id AND day = substr(OLD.capture_local, 1, 10) AND kind = OLD.kind
       AND count = 0;
    INSERT INTO asset_day_counts (library_id, day, kind, count)
    SELECT NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1
     WHERE NEW.trashed_at IS NULL
    ON CONFLICT (library_id, day, kind) DO UPDATE SET count = count + 1;
END;

-- Facets and smart rules only look at media outside the trash: partial
-- indexes keep covering those queries (and skip trashed media).
DROP INDEX assets_camera;
DROP INDEX assets_lens;
DROP INDEX assets_format;
CREATE INDEX assets_camera ON assets (library_id, camera_model, camera_make) WHERE trashed_at IS NULL;
CREATE INDEX assets_lens ON assets (library_id, lens_model) WHERE trashed_at IS NULL;
CREATE INDEX assets_format ON assets (library_id, format) WHERE trashed_at IS NULL;
