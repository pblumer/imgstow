-- Roles per library (IAM-01.3, ADR 0055): on a server an account sees a
-- library only as a member, as viewer, editor or administrator. The desktop
-- has no accounts and leaves this empty.
CREATE TABLE library_members (
    library_id TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('viewer', 'editor', 'admin')),
    added_at TEXT NOT NULL,
    PRIMARY KEY (library_id, user_id)
);
CREATE INDEX library_members_user ON library_members (user_id);
