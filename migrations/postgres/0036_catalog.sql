-- imgstow catalog schema on PostgreSQL (ADR 0063), equal to the SQLite schema
-- after its migration 0036. Later changes get the same version number in both
-- migration sets.
--
-- Type mapping (ADR 0063):
-- * TEXT stays TEXT: ids (UUIDv7 strings), RFC 3339 timestamps, enumerations
--   and JSON documents, so that the shared queries compare and sort alike.
-- * INTEGER becomes BIGINT; 0/1 flags become BOOLEAN.
-- * REAL becomes DOUBLE PRECISION.
-- * Row ids of SQLite (INTEGER PRIMARY KEY) become identity columns.
-- The database must sort text by bytes (collation C), like SQLite; the
-- catalog refuses others.

-- Text search (ADR 0020): trigrams over a lower-case form without accents.
CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE EXTENSION IF NOT EXISTS unaccent;

CREATE TABLE libraries (
    id                    TEXT PRIMARY KEY NOT NULL,
    name                  TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    created_at            TEXT NOT NULL,
    trash_retention_days  BIGINT NOT NULL DEFAULT 30 CHECK (trash_retention_days BETWEEN 1 AND 3650)
);

CREATE TABLE storage_roots (
    id                 TEXT PRIMARY KEY NOT NULL,
    library_id         TEXT NOT NULL REFERENCES libraries (id),
    provider           TEXT NOT NULL CHECK (provider IN ('filesystem', 's3')),
    location           TEXT NOT NULL,
    display_name       TEXT NOT NULL,
    access_mode        TEXT NOT NULL CHECK (access_mode IN ('read_only', 'read_write')),
    availability       TEXT NOT NULL CHECK (availability IN ('unknown', 'online', 'offline')),
    created_at         TEXT NOT NULL,
    last_scan_at       TEXT,
    scan_filter        TEXT,
    auto_scan_minutes  BIGINT CHECK (auto_scan_minutes IS NULL OR auto_scan_minutes BETWEEN 5 AND 10080),
    -- Endpoint, region, bucket, prefix, addressing and credential id of an S3
    -- root as JSON; NULL for folders. Never a secret.
    connection         TEXT,
    CHECK ((provider = 's3') = (connection IS NOT NULL)),
    UNIQUE (library_id, provider, location)
);

CREATE TABLE assets (
    id                  TEXT PRIMARY KEY NOT NULL,
    library_id          TEXT NOT NULL REFERENCES libraries (id),
    kind                TEXT NOT NULL,
    format              TEXT NOT NULL,
    capture_local       TEXT NOT NULL,
    capture_offset      TEXT,
    capture_source      TEXT NOT NULL,
    capture_sort        TEXT NOT NULL,
    width               BIGINT CHECK (width IS NULL OR width > 0),
    height              BIGINT CHECK (height IS NULL OR height > 0),
    orientation         BIGINT CHECK (orientation IS NULL OR orientation BETWEEN 1 AND 8),
    duration_ms         BIGINT CHECK (duration_ms IS NULL OR duration_ms >= 0),
    camera_make         TEXT,
    camera_model        TEXT,
    lens_model          TEXT,
    gps_latitude        DOUBLE PRECISION CHECK (gps_latitude IS NULL OR gps_latitude BETWEEN -90 AND 90),
    gps_longitude       DOUBLE PRECISION CHECK (gps_longitude IS NULL OR gps_longitude BETWEEN -180 AND 180),
    video_codec         TEXT,
    audio_codec         TEXT,
    revision            BIGINT NOT NULL DEFAULT 1,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    rating              BIGINT NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
    favorite            BOOLEAN NOT NULL DEFAULT FALSE,
    flag                TEXT NOT NULL DEFAULT 'none' CHECK (flag IN ('none', 'pick', 'reject')),
    trashed_at          TEXT,
    title               TEXT,
    description         TEXT,
    creator             TEXT,
    copyright           TEXT,
    keywords            TEXT CHECK (keywords IS NULL OR pg_input_is_valid(keywords, 'jsonb')),
    file_rating         BIGINT CHECK (file_rating BETWEEN -1 AND 5),
    paired_photo_id     TEXT REFERENCES assets (id),
    motion_video_bytes  BIGINT CHECK (motion_video_bytes IS NULL OR motion_video_bytes > 0)
);

CREATE TABLE asset_locations (
    id                   TEXT PRIMARY KEY NOT NULL,
    asset_id             TEXT NOT NULL REFERENCES assets (id),
    storage_root_id      TEXT NOT NULL REFERENCES storage_roots (id),
    relative_path        TEXT NOT NULL,
    collision_key        TEXT NOT NULL,
    size_bytes           BIGINT NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns       BIGINT,
    content_sha256       TEXT NOT NULL CHECK (length(content_sha256) = 64),
    presence             TEXT NOT NULL CHECK (presence IN ('present', 'missing')),
    last_seen_job        TEXT,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL,
    parent_path          TEXT NOT NULL DEFAULT '',
    metadata_version     BIGINT NOT NULL DEFAULT 0 CHECK (metadata_version >= 0),
    sidecar_path         TEXT,
    sidecar_size         BIGINT CHECK (sidecar_size >= 0),
    sidecar_modified_ns  BIGINT,
    xmp_revision         BIGINT,
    xmp_error            TEXT,
    verified_at          TEXT,
    UNIQUE (storage_root_id, relative_path)
);

CREATE TABLE derivatives (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    variant     TEXT NOT NULL,
    status      TEXT NOT NULL CHECK (status IN ('ready', 'failed')),
    generator   TEXT NOT NULL,
    error       TEXT,
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (library_id, sha256, variant)
);

CREATE TABLE audit_events (
    id       BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    at       TEXT NOT NULL,
    action   TEXT NOT NULL,
    subject  TEXT NOT NULL,
    details  TEXT NOT NULL CHECK (pg_input_is_valid(details, 'jsonb'))
);

CREATE TABLE asset_day_counts (
    library_id  TEXT NOT NULL,
    day         TEXT NOT NULL,
    kind        TEXT NOT NULL,
    count       BIGINT NOT NULL CHECK (count >= 0),
    PRIMARY KEY (library_id, day, kind)
);

CREATE TABLE tags (
    id          TEXT PRIMARY KEY NOT NULL,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    path        TEXT NOT NULL CHECK (length(path) BETWEEN 1 AND 1200),
    key         TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    UNIQUE (library_id, key)
);

CREATE TABLE asset_tags (
    asset_id  TEXT NOT NULL REFERENCES assets (id),
    tag_id    TEXT NOT NULL REFERENCES tags (id),
    PRIMARY KEY (asset_id, tag_id)
);

CREATE TABLE albums (
    id              TEXT PRIMARY KEY NOT NULL,
    library_id      TEXT NOT NULL REFERENCES libraries (id),
    parent_id       TEXT REFERENCES albums (id),
    kind            TEXT NOT NULL CHECK (kind IN ('album', 'folder')),
    name            TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 800),
    name_key        TEXT NOT NULL,
    revision        BIGINT NOT NULL DEFAULT 1 CHECK (revision >= 1),
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    cover_asset_id  TEXT
);

CREATE TABLE album_items (
    album_id  TEXT NOT NULL REFERENCES albums (id),
    asset_id  TEXT NOT NULL REFERENCES assets (id),
    added_at  TEXT NOT NULL,
    position  BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (album_id, asset_id)
);

CREATE TABLE smart_albums (
    id          TEXT PRIMARY KEY NOT NULL,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 800),
    name_key    TEXT NOT NULL,
    rule        TEXT NOT NULL CHECK (pg_input_is_valid(rule, 'jsonb')),
    revision    BIGINT NOT NULL DEFAULT 1 CHECK (revision >= 1),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE excluded_files (
    storage_root_id  TEXT NOT NULL REFERENCES storage_roots (id),
    relative_path    TEXT NOT NULL,
    size_bytes       BIGINT NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns   BIGINT,
    excluded_at      TEXT NOT NULL,
    PRIMARY KEY (storage_root_id, relative_path)
);

CREATE TABLE imports (
    id               TEXT PRIMARY KEY NOT NULL,
    library_id       TEXT NOT NULL REFERENCES libraries (id),
    target_root_id   TEXT NOT NULL REFERENCES storage_roots (id),
    source           TEXT NOT NULL,
    layout           TEXT NOT NULL CHECK (layout IN ('year_month', 'year_month_day', 'year', 'flat')),
    status           TEXT NOT NULL CHECK (status IN
                       ('planning', 'planned', 'copying', 'finished', 'failed', 'discarded')),
    plan_job_id      TEXT,
    copy_job_id      TEXT,
    message          TEXT,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    source_kind      TEXT NOT NULL DEFAULT 'folder' CHECK (source_kind IN ('folder', 'takeout')),
    media_root       TEXT,
    extract_dir      TEXT,
    archives         BIGINT NOT NULL DEFAULT 0 CHECK (archives >= 0),
    takeout_trashed  BIGINT NOT NULL DEFAULT 0 CHECK (takeout_trashed >= 0),
    export_manifest  TEXT,
    export_library   TEXT
);

CREATE TABLE import_items (
    import_id       TEXT NOT NULL REFERENCES imports (id) ON DELETE CASCADE,
    seq             BIGINT NOT NULL,
    id              TEXT NOT NULL UNIQUE,
    source_path     TEXT NOT NULL,
    format          TEXT NOT NULL,
    size_bytes      BIGINT NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns  BIGINT,
    sha256          TEXT,
    capture_local   TEXT,
    action          TEXT NOT NULL CHECK (action IN ('copy', 'duplicate', 'error')),
    duplicate_of    TEXT,
    target_path     TEXT,
    target_key      TEXT,
    renamed         BOOLEAN NOT NULL DEFAULT FALSE,
    state           TEXT NOT NULL CHECK (state IN
                      ('planned', 'staged', 'published', 'committed', 'skipped', 'failed')),
    message         TEXT,
    asset_id        TEXT,
    sidecar_path    TEXT,
    PRIMARY KEY (import_id, seq),
    CHECK (action <> 'copy' OR (target_path IS NOT NULL AND target_key IS NOT NULL AND sha256 IS NOT NULL))
);

CREATE TABLE duplicate_ignores (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    PRIMARY KEY (library_id, sha256)
);

-- One search document per asset; `norm` is the lower-case text without
-- accents that the trigram index covers.
CREATE TABLE search_docs (
    id        BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    asset_id  TEXT NOT NULL UNIQUE,
    text      TEXT NOT NULL,
    norm      TEXT NOT NULL DEFAULT ''
);

CREATE TABLE jobs (
    id               TEXT PRIMARY KEY NOT NULL,
    kind             TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 32),
    library_id       TEXT NOT NULL REFERENCES libraries (id),
    storage_root_id  TEXT REFERENCES storage_roots (id),
    status           TEXT NOT NULL CHECK (status IN
                       ('queued', 'running', 'succeeded', 'completed_with_errors',
                        'failed', 'cancelled', 'interrupted', 'paused')),
    discovered       BIGINT NOT NULL DEFAULT 0,
    processed        BIGINT NOT NULL DEFAULT 0,
    added            BIGINT NOT NULL DEFAULT 0,
    updated          BIGINT NOT NULL DEFAULT 0,
    unchanged        BIGINT NOT NULL DEFAULT 0,
    missing          BIGINT NOT NULL DEFAULT 0,
    error_count      BIGINT NOT NULL DEFAULT 0,
    warning_count    BIGINT NOT NULL DEFAULT 0,
    message          TEXT,
    created_at       TEXT NOT NULL,
    finished_at      TEXT
);

CREATE TABLE job_issues (
    id          BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    job_id      TEXT NOT NULL REFERENCES jobs (id),
    severity    TEXT NOT NULL CHECK (severity IN ('warning', 'error')),
    item        TEXT NOT NULL,
    message     TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE TABLE file_deletions (
    id               BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    library_id       TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    asset_id         TEXT NOT NULL,
    storage_root_id  TEXT NOT NULL,
    relative_path    TEXT NOT NULL,
    size_bytes       BIGINT NOT NULL CHECK (size_bytes >= 0),
    modified_at_ns   BIGINT,
    state            TEXT NOT NULL CHECK (state IN ('planned', 'deleted', 'gone', 'kept', 'failed')),
    message          TEXT,
    created_at       TEXT NOT NULL,
    finished_at      TEXT
);

CREATE TABLE integrity_findings (
    id               BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    job_id           TEXT NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    kind             TEXT NOT NULL CHECK (kind IN
                       ('catalog', 'offline', 'foreign_folder', 'missing', 'changed', 'damaged', 'unlisted')),
    storage_root_id  TEXT,
    relative_path    TEXT,
    asset_id         TEXT,
    detail           TEXT NOT NULL,
    suggestion       TEXT NOT NULL,
    created_at       TEXT NOT NULL
);

CREATE TABLE edit_variants (
    id          TEXT PRIMARY KEY NOT NULL,
    asset_id    TEXT NOT NULL REFERENCES assets (id),
    name        TEXT NOT NULL,
    name_key    TEXT NOT NULL,
    head        BIGINT NOT NULL CHECK (head >= 0),
    latest      BIGINT NOT NULL CHECK (latest >= head),
    edited      BOOLEAN NOT NULL,
    revision    BIGINT NOT NULL DEFAULT 1,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    UNIQUE (asset_id, name_key)
);

CREATE TABLE edit_revisions (
    variant_id  TEXT NOT NULL REFERENCES edit_variants (id),
    number      BIGINT NOT NULL CHECK (number >= 1),
    recipe      TEXT NOT NULL,
    edited      BOOLEAN NOT NULL,
    created_at  TEXT NOT NULL,
    PRIMARY KEY (variant_id, number)
);

CREATE TABLE edit_presets (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    name_key    TEXT NOT NULL UNIQUE,
    recipe      TEXT NOT NULL,
    revision    BIGINT NOT NULL DEFAULT 1,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE perceptual_hashes (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    dhash       BIGINT,
    error       TEXT,
    generator   TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    CHECK ((dhash IS NULL) <> (error IS NULL)),
    PRIMARY KEY (library_id, sha256)
);

CREATE TABLE similar_ignores (
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    sha256      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    PRIMARY KEY (library_id, sha256)
);

CREATE TABLE server_settings (
    key         TEXT PRIMARY KEY NOT NULL,
    value       TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE exports (
    id                 TEXT PRIMARY KEY NOT NULL,
    library_id         TEXT NOT NULL REFERENCES libraries (id),
    job_id             TEXT NOT NULL,
    parent             TEXT NOT NULL,
    folder             TEXT NOT NULL,
    status             TEXT NOT NULL CHECK (status IN ('running', 'finished', 'failed', 'cancelled')),
    include_trashed    BOOLEAN NOT NULL,
    assets             BIGINT NOT NULL DEFAULT 0 CHECK (assets >= 0),
    files              BIGINT NOT NULL DEFAULT 0 CHECK (files >= 0),
    bytes              BIGINT NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    message            TEXT,
    created_at         TEXT NOT NULL,
    finished_at        TEXT,
    include_originals  BOOLEAN NOT NULL DEFAULT FALSE,
    kind               TEXT NOT NULL DEFAULT 'metadata' CHECK (kind IN ('metadata', 'photos', 'videos'))
);

CREATE TABLE transfers (
    id              TEXT PRIMARY KEY NOT NULL,
    library_id      TEXT NOT NULL REFERENCES libraries (id),
    target_root_id  TEXT NOT NULL REFERENCES storage_roots (id),
    mode            TEXT NOT NULL CHECK (mode IN ('copy', 'move')),
    status          TEXT NOT NULL CHECK (status IN ('planned', 'copying', 'finished', 'discarded')),
    copy_job_id     TEXT,
    message         TEXT,
    already_there   BIGINT NOT NULL DEFAULT 0 CHECK (already_there >= 0),
    unavailable     BIGINT NOT NULL DEFAULT 0 CHECK (unavailable >= 0),
    created_at      TEXT NOT NULL
);

CREATE TABLE transfer_items (
    transfer_id         TEXT NOT NULL REFERENCES transfers (id) ON DELETE CASCADE,
    seq                 BIGINT NOT NULL,
    id                  TEXT NOT NULL UNIQUE,
    asset_id            TEXT NOT NULL,
    source_location_id  TEXT NOT NULL,
    source_root_id      TEXT NOT NULL,
    source_path         TEXT NOT NULL,
    source_sidecar      TEXT,
    size_bytes          BIGINT NOT NULL CHECK (size_bytes >= 0),
    sha256              TEXT NOT NULL CHECK (length(sha256) = 64),
    target_path         TEXT NOT NULL,
    target_key          TEXT NOT NULL,
    state               TEXT NOT NULL CHECK (state IN
                          ('planned', 'staged', 'published', 'committed', 'cleaned', 'kept', 'skipped', 'failed')),
    message             TEXT,
    PRIMARY KEY (transfer_id, seq)
);

CREATE TABLE offline_pinned_assets (
    asset_id    TEXT PRIMARY KEY NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    pinned_at   TEXT NOT NULL
);

CREATE TABLE offline_pinned_albums (
    album_id    TEXT PRIMARY KEY NOT NULL REFERENCES albums (id) ON DELETE CASCADE,
    library_id  TEXT NOT NULL REFERENCES libraries (id),
    pinned_at   TEXT NOT NULL
);

CREATE TABLE offline_copies (
    sha256      TEXT PRIMARY KEY NOT NULL CHECK (length(sha256) = 64),
    size_bytes  BIGINT NOT NULL CHECK (size_bytes >= 0),
    stored_at   TEXT NOT NULL
);

CREATE TABLE import_takeout (
    import_id      TEXT NOT NULL REFERENCES imports (id) ON DELETE CASCADE,
    seq            BIGINT NOT NULL,
    sidecar_state  TEXT NOT NULL CHECK (sidecar_state IN ('found', 'missing', 'ambiguous')),
    sidecar        TEXT,
    taken_at       BIGINT,
    latitude       DOUBLE PRECISION CHECK (latitude IS NULL OR latitude BETWEEN -90 AND 90),
    longitude      DOUBLE PRECISION CHECK (longitude IS NULL OR longitude BETWEEN -180 AND 180),
    description    TEXT,
    favorite       BOOLEAN NOT NULL DEFAULT FALSE,
    album          TEXT,
    PRIMARY KEY (import_id, seq)
);

CREATE TABLE users (
    id                   TEXT PRIMARY KEY NOT NULL,
    username             TEXT NOT NULL,
    username_key         TEXT NOT NULL UNIQUE,
    display_name         TEXT NOT NULL,
    password_hash        TEXT NOT NULL,
    is_admin             BOOLEAN NOT NULL DEFAULT FALSE,
    disabled_at          TEXT,
    created_at           TEXT NOT NULL,
    password_changed_at  TEXT NOT NULL,
    revision             BIGINT NOT NULL DEFAULT 1
);

CREATE TABLE user_sessions (
    id            TEXT PRIMARY KEY NOT NULL,
    user_id       TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash    TEXT NOT NULL UNIQUE,
    created_at    TEXT NOT NULL,
    last_seen_at  TEXT NOT NULL,
    expires_at    TEXT NOT NULL,
    client        TEXT NOT NULL DEFAULT ''
);

CREATE TABLE library_members (
    library_id  TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    user_id     TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role        TEXT NOT NULL CHECK (role IN ('viewer', 'editor', 'admin')),
    added_at    TEXT NOT NULL,
    PRIMARY KEY (library_id, user_id)
);

CREATE TABLE asset_marks (
    user_id     TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    asset_id    TEXT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    rating      BIGINT NOT NULL CHECK (rating BETWEEN 0 AND 5),
    favorite    BOOLEAN NOT NULL,
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (user_id, asset_id)
);

CREATE TABLE share_links (
    id              TEXT PRIMARY KEY NOT NULL,
    album_id        TEXT NOT NULL REFERENCES albums (id) ON DELETE CASCADE,
    library_id      TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    token_hash      TEXT NOT NULL UNIQUE,
    created_by      TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at      TEXT NOT NULL,
    expires_at      TEXT NOT NULL,
    revoked_at      TEXT,
    allow_download  BOOLEAN NOT NULL,
    show_location   BOOLEAN NOT NULL,
    last_used_at    TEXT
);

CREATE INDEX asset_locations_asset ON asset_locations (asset_id);
CREATE INDEX asset_locations_collision ON asset_locations (storage_root_id, collision_key);
CREATE INDEX asset_locations_sha256 ON asset_locations (content_sha256);
CREATE INDEX audit_events_subject ON audit_events (subject, id);
CREATE INDEX asset_locations_folder ON asset_locations (storage_root_id, parent_path);
CREATE INDEX asset_tags_tag ON asset_tags (tag_id, asset_id);
CREATE UNIQUE INDEX albums_sibling_name ON albums (library_id, coalesce(parent_id, ''), name_key);
CREATE INDEX albums_parent ON albums (parent_id);
CREATE INDEX album_items_asset ON album_items (asset_id, album_id);
CREATE UNIQUE INDEX smart_albums_name ON smart_albums (library_id, name_key);
CREATE INDEX asset_locations_missing ON asset_locations (asset_id) WHERE presence = 'missing';
CREATE INDEX asset_locations_root_assets ON asset_locations (storage_root_id, presence, asset_id);
CREATE INDEX assets_timeline ON assets (library_id, capture_local DESC, id DESC, kind, trashed_at);
CREATE INDEX assets_trashed ON assets (library_id, trashed_at) WHERE trashed_at IS NOT NULL;
CREATE INDEX assets_camera ON assets (library_id, camera_model, camera_make) WHERE trashed_at IS NULL;
CREATE INDEX assets_lens ON assets (library_id, lens_model) WHERE trashed_at IS NULL;
CREATE INDEX assets_format ON assets (library_id, format) WHERE trashed_at IS NULL;
CREATE INDEX imports_library ON imports (library_id, created_at DESC);
CREATE INDEX import_items_state ON import_items (import_id, state, seq);
CREATE INDEX import_items_target ON import_items (target_key) WHERE action = 'copy';
CREATE INDEX album_items_position ON album_items (album_id, position, asset_id);
CREATE INDEX jobs_library ON jobs (library_id, created_at DESC);
CREATE INDEX jobs_active_root ON jobs (storage_root_id, status);
CREATE INDEX job_issues_job ON job_issues (job_id, id);
CREATE INDEX file_deletions_planned ON file_deletions (id) WHERE state = 'planned';
CREATE INDEX integrity_findings_job ON integrity_findings (job_id, kind, id);
CREATE INDEX edit_variants_edited ON edit_variants (edited, asset_id);
CREATE INDEX assets_position ON assets (library_id, gps_latitude, gps_longitude, trashed_at, capture_sort, id)
    WHERE gps_latitude IS NOT NULL AND gps_longitude IS NOT NULL;
CREATE INDEX exports_library ON exports (library_id, created_at DESC);
CREATE INDEX exports_status ON exports (status);
CREATE INDEX assets_paired_photo ON assets (paired_photo_id) WHERE paired_photo_id IS NOT NULL;
CREATE INDEX transfers_library ON transfers (library_id, created_at);
CREATE INDEX transfer_items_state ON transfer_items (transfer_id, state, seq);
CREATE INDEX transfer_items_target ON transfer_items (target_key);
CREATE INDEX offline_pinned_assets_library ON offline_pinned_assets (library_id);
CREATE INDEX offline_pinned_albums_library ON offline_pinned_albums (library_id);
CREATE INDEX user_sessions_user ON user_sessions (user_id);
CREATE INDEX library_members_user ON library_members (user_id);
CREATE INDEX asset_marks_asset ON asset_marks (asset_id);
CREATE INDEX share_links_album ON share_links (album_id);
CREATE INDEX share_links_library ON share_links (library_id);
CREATE INDEX search_docs_norm ON search_docs USING gin (norm gin_trgm_ops);

-- The searchable text of an asset, as in SQLite's view `search_text`.
CREATE VIEW search_text AS
SELECT a.id AS asset_id,
       concat_ws(' ',
           a.format, a.camera_make, a.camera_model, a.lens_model,
           a.title, a.description, a.creator,
           (SELECT string_agg(k.value, ' ') FROM jsonb_array_elements_text(a.keywords::jsonb) AS k (value)),
           (SELECT string_agg(l.relative_path, ' ') FROM asset_locations l WHERE l.asset_id = a.id),
           (SELECT string_agg(t.path, ' ') FROM asset_tags at JOIN tags t ON t.id = at.tag_id
             WHERE at.asset_id = a.id),
           (SELECT string_agg(al.name, ' ') FROM album_items i JOIN albums al ON al.id = i.album_id
             WHERE i.asset_id = a.id)
       ) AS text
  FROM assets a;

-- Rewrites the search document of one asset (none if the asset is gone).
CREATE FUNCTION search_refresh(asset TEXT) RETURNS void LANGUAGE sql AS $$
    INSERT INTO search_docs (asset_id, text)
    SELECT asset_id, text FROM search_text WHERE asset_id = asset
        ON CONFLICT (asset_id) DO UPDATE SET text = excluded.text
     WHERE search_docs.text IS DISTINCT FROM excluded.text;
$$;

CREATE FUNCTION search_docs_norm() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.norm := lower(unaccent(NEW.text));
    RETURN NEW;
END $$;
CREATE TRIGGER search_docs_norm BEFORE INSERT OR UPDATE OF text ON search_docs
    FOR EACH ROW EXECUTE FUNCTION search_docs_norm();

CREATE FUNCTION search_assets_delete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM search_docs WHERE asset_id = OLD.id;
    RETURN NULL;
END $$;
CREATE TRIGGER search_assets_delete AFTER DELETE ON assets
    FOR EACH ROW EXECUTE FUNCTION search_assets_delete();

CREATE FUNCTION search_assets_update() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM search_refresh(NEW.id);
    RETURN NULL;
END $$;
CREATE TRIGGER search_assets_update
    AFTER UPDATE OF format, camera_make, camera_model, lens_model, title, description, creator, keywords ON assets
    FOR EACH ROW EXECUTE FUNCTION search_assets_update();

-- Locations, tags and album items: the asset of the new and the old row.
CREATE FUNCTION search_member_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        PERFORM search_refresh(NEW.asset_id);
    END IF;
    IF TG_OP IN ('DELETE', 'UPDATE') AND (TG_OP = 'DELETE' OR OLD.asset_id IS DISTINCT FROM NEW.asset_id) THEN
        PERFORM search_refresh(OLD.asset_id);
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER search_locations AFTER INSERT OR DELETE OR UPDATE OF relative_path, asset_id ON asset_locations
    FOR EACH ROW EXECUTE FUNCTION search_member_changed();
CREATE TRIGGER search_tags AFTER INSERT OR DELETE ON asset_tags
    FOR EACH ROW EXECUTE FUNCTION search_member_changed();
CREATE TRIGGER search_album_items AFTER INSERT OR DELETE ON album_items
    FOR EACH ROW EXECUTE FUNCTION search_member_changed();

CREATE FUNCTION search_tag_rename() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM search_refresh(asset_id) FROM asset_tags WHERE tag_id = NEW.id;
    RETURN NULL;
END $$;
CREATE TRIGGER search_tag_rename AFTER UPDATE OF path ON tags
    FOR EACH ROW EXECUTE FUNCTION search_tag_rename();

CREATE FUNCTION search_album_rename() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM search_refresh(asset_id) FROM album_items WHERE album_id = NEW.id;
    RETURN NULL;
END $$;
CREATE TRIGGER search_album_rename AFTER UPDATE OF name ON albums
    FOR EACH ROW EXECUTE FUNCTION search_album_rename();

-- Media per day for the timeline (shown: not trashed, not the video of a live
-- photo), as SQLite's triggers `asset_day_counts_*` keep them.
CREATE FUNCTION asset_day_counts_change(lib TEXT, d TEXT, k TEXT, delta BIGINT) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    IF delta > 0 THEN
        INSERT INTO asset_day_counts (library_id, day, kind, count) VALUES (lib, d, k, delta)
            ON CONFLICT (library_id, day, kind) DO UPDATE SET count = asset_day_counts.count + delta;
    ELSE
        UPDATE asset_day_counts SET count = count + delta WHERE library_id = lib AND day = d AND kind = k;
        DELETE FROM asset_day_counts WHERE library_id = lib AND day = d AND kind = k AND count = 0;
    END IF;
END $$;

CREATE FUNCTION asset_day_counts() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    old_shown BOOLEAN := TG_OP <> 'INSERT' AND OLD.trashed_at IS NULL AND OLD.paired_photo_id IS NULL;
    new_shown BOOLEAN := TG_OP <> 'DELETE' AND NEW.trashed_at IS NULL AND NEW.paired_photo_id IS NULL;
BEGIN
    IF TG_OP = 'UPDATE'
       AND OLD.library_id = NEW.library_id
       AND substr(OLD.capture_local, 1, 10) = substr(NEW.capture_local, 1, 10)
       AND OLD.kind = NEW.kind
       AND old_shown = new_shown THEN
        RETURN NULL;
    END IF;
    IF old_shown THEN
        PERFORM asset_day_counts_change(OLD.library_id, substr(OLD.capture_local, 1, 10), OLD.kind, -1);
    END IF;
    IF new_shown THEN
        PERFORM asset_day_counts_change(NEW.library_id, substr(NEW.capture_local, 1, 10), NEW.kind, 1);
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER asset_day_counts
    AFTER INSERT OR DELETE OR UPDATE OF library_id, capture_local, kind, trashed_at, paired_photo_id ON assets
    FOR EACH ROW EXECUTE FUNCTION asset_day_counts();
