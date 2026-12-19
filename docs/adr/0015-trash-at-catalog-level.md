# 0015 Trash at catalog level for referenced folders

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-03.6, LIB-03.1, CAT-05, CAT-06, API-02, PERF-03

## Context

LIB-03.6 asks for a trash with a retention period. It also asks to keep three
removals apart: from an album, from the catalog and from storage. Media that are only
referenced read-only must never be deleted physically. So far every storage root is
a referenced folder with `access_mode = read_only`. The managed library (M1 item 6) is
the first place where imgstow will own files. Removing a medium from the catalog must
also survive the next scan: a referenced file that is still in its folder would
otherwise come straight back as a new medium.

## Decision

- **Three removals, three actions.**
  - "Remove from album" only drops the album item (ADR 0013).
  - "Move to trash" hides a medium everywhere: in the timeline, in folders, albums,
    smart albums, tag counts and facets. It keeps all marks, tags and album items, so
    "Restore" brings it back unchanged.
  - "Remove for good" deletes the catalog records (asset, locations, tags, album
    items). It is only possible for media in the trash.
  - imgstow never deletes a file. Deleting from storage will be added for managed
    storage, together with the intent journal (CAT-05). *Update: done in ADR 0028,
    for managed folders only and only on explicit request.*
- **A column, not a table.** `assets.trashed_at` marks a trashed medium. Every
  timeline query gets `trashed_at IS NULL` (or `IS NOT NULL` for the trash view,
  `trash=true`). The timeline index carries the column. The triggers that maintain
  the day counts (ADR 0011) count only media outside the trash and react to
  `trashed_at` changes. The library summary therefore stays a lookup in the
  maintained counts. Facet and camera indexes are partial (`WHERE trashed_at IS
  NULL`).
- **Trashing is a change of the asset.** It raises the revision, writes an audit
  event and publishes `assets` and `albums` events. Batches of 1 to 5000 media are
  handled like other batch changes; ids of other libraries are ignored.
- **Retention per library.** `libraries.trash_retention_days` defaults to 30 and may
  range from 1 to 3650 (`PATCH /libraries/{id}`). A background task runs at start and
  every 6 hours. It removes trashed media older than the retention period, in chunks of
  1000, with the audit reason `retention`.
- **Excluded files.** A purge records every copy of the medium in `excluded_files`
  (storage root, relative path, size and modification time). A scan skips an excluded
  file while size and modification time are unchanged. A changed file (edited, or
  replaced under the same name) loses its exclusion and is cataloged as a new medium.
  Deleting the file and adding it again under the same name with the same size and
  time keeps it excluded; adding the folder again as a new storage root starts with no
  exclusions.
- **Confirmation before every irreversible step.** The web UI confirms "Move to
  trash" (Delete or Backspace, or the button in the details panel). The text names the
  retention period and that files stay unchanged. "Remove for good" and "Empty trash"
  are confirmed with the consequence (marks, tags and album items are lost; the files
  remain; a rescan leaves them out). "Restore" needs no confirmation.

## Alternatives considered

- *A separate trash table with a copy of the asset*: an explicit snapshot, but every
  reference (album items, tags, locations) would have to move with it and back.
- *Purge without exclusions*: simpler, but the next scan would re-add the file.
  "Remove" would then be a short-lived hide that also loses all marks.
- *A per-library ignore list of patterns*: useful later for whole folders. For single
  media the file identity (path, size, time) is more precise and needs no editing.
- *Intent journal now*: CAT-05 protects multi-step writes to storage. The trash only
  writes to the catalog, inside single SQLite transactions. The journal follows with
  the managed import, the first operation that writes files.

## Consequences

- Every timeline query carries one more predicate; with the column in the timeline
  index the measured cost stays within noise (`poc-results.md`).
- A purge is a catalog deletion: it cannot be undone, but the files are untouched.
  There is no way yet to lift an exclusion except changing the file; a "show excluded
  files" view can follow when needed.
- Removing a storage root (not implemented yet) has to remove its exclusions too.
- The trash count is a timeline total over the trash (partial index on trashed media),
  which is cheap because the trash stays small compared to the library.
