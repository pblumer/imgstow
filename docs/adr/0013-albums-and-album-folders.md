# 0013 Albums and album folders

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-03.1, CAT-06, API-02

## Context

LIB-03.1 asks for nested albums or albums grouped in album folders, with a medium in
several albums without duplicating files. Albums are catalog data; the originals
stay read-only. As with ratings and tags (ADR 0012), several windows can change the
same album, and nothing may be overwritten silently (CAT-06).

## Decision

- **Two kinds**: album folders contain albums and other folders; albums contain media.
  An album cannot contain an album. This keeps one meaning per item in the sidebar
  (open a folder, show an album) and avoids the question whether a parent album also
  shows its children's media. Folders nest at most 20 levels.
- **Membership is a relation** (`album_items(album_id, asset_id, added_at)`), so a
  medium can be in any number of albums and files are never copied. Adding is
  idempotent; adding and removing up to 5000 media runs in one transaction and
  reports media unknown in the library.
- **Names** are NFC, trimmed, 1 to 200 characters without control characters, and
  unique among siblings case-insensitively (a unique index on library, parent and
  lowercase name). The same name may exist in different folders.
- **Revisions**: renaming, moving and deleting carry the album's revision; a stale
  one is `409`. The web client then reloads the albums and continues from the
  current state, so a second "Save" is a conscious decision. Adding and removing
  media does not need a revision: both are idempotent and commute.
- **Safe deletion**: deleting an album removes only its assignments; the media stay
  in the library and in other albums. Folders are deleted only when empty, so no
  subtree disappears by accident. A folder cannot be moved into itself or below
  itself; moves that would exceed the depth limit are refused.
- **Album view** = the timeline with `album=<id>` (same sections, sorting and filters
  as everywhere). A manual order inside an album and cover images come later
  (since 2026-12-19: ADR 0023).
- **Events**: a new `albums` server-sent event makes other windows reload the album
  list, the album view and the details panel (which lists a medium's albums).
  Creations, changes, deletions and membership changes are audited without names.

## Alternatives considered

- *Albums that contain albums*: more flexible, but every album view would need a
  rule for nested contents, and moving an album would change what another album
  shows.
- *Deleting a folder recursively*: one click could remove many albums; refusing
  non-empty folders is safer and still quick (move or delete the albums first).
- *Last write wins for renames*: simplest, but a rename in another window would be
  lost without notice.

## Consequences

- Measured (i7-13700H, synthetic catalog, p95): an album with 5000 media shows its
  days in 20 ms and the first page with total in 40 ms at 100'000 media
  (28/59 ms at 1'000'000); adding 5000 media takes about 0.14 s.
- Smart albums (saved rules, LIB-03.2) are the next step and will reuse the timeline
  filters; manual ordering and cover images remain open.
