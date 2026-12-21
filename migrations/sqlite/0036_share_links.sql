-- Share links (IAM-01.4, ADR 0057): read-only links to one album for people
-- without an account. Only the SHA-256 of a link's token is kept; a link
-- ends at its expiry or when it is revoked, and goes with its album.
CREATE TABLE share_links (
    id TEXT PRIMARY KEY NOT NULL,
    album_id TEXT NOT NULL REFERENCES albums (id) ON DELETE CASCADE,
    library_id TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    allow_download INTEGER NOT NULL CHECK (allow_download IN (0, 1)),
    show_location INTEGER NOT NULL CHECK (show_location IN (0, 1)),
    last_used_at TEXT
);
CREATE INDEX share_links_album ON share_links (album_id);
CREATE INDEX share_links_library ON share_links (library_id);
