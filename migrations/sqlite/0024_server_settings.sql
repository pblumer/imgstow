-- Settings of the whole server, as JSON per key. The first is the map's
-- online tile provider (LIB-02.6, ADR 0040): absent until the user chooses
-- one, so no tile is ever requested without consent.
CREATE TABLE server_settings (
    key         TEXT PRIMARY KEY NOT NULL,
    value       TEXT NOT NULL,
    updated_at  TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Map view: media with a position, per library (the rest is never read).
-- Covering the grouping query: 250'000 positions in 0.4 s for the whole world.
CREATE INDEX assets_position ON assets (library_id, gps_latitude, gps_longitude, trashed_at, capture_sort, id)
    WHERE gps_latitude IS NOT NULL AND gps_longitude IS NOT NULL;
