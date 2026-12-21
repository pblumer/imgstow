-- Personal marks (IAM-01.4, ADR 0056): on a server each account keeps its own
-- stars and favourite per medium. Where an account has none, it sees the
-- library's shared marks in `assets`, which alone go into XMP sidecars and
-- exports. The desktop has no accounts and leaves this empty.
CREATE TABLE asset_marks (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    asset_id TEXT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    rating INTEGER NOT NULL CHECK (rating BETWEEN 0 AND 5),
    favorite INTEGER NOT NULL CHECK (favorite IN (0, 1)),
    updated_at TEXT NOT NULL,
    PRIMARY KEY (user_id, asset_id)
);
CREATE INDEX asset_marks_asset ON asset_marks (asset_id);
