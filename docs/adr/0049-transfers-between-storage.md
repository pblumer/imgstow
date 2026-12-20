# 0049 Transfers between storage: copy, move, replicate

- Status: Accepted
- Date: 2026-12-20
- Requirements: STO-03 (storage modes, migration, replication), CAT-05
  (journal), QA-03
- Builds on: ADR 0030 (import journal), ADR 0038 (sidecars), ADR 0047, 0048
  (S3)

## Context

The specification names four storage modes: only local, only object storage,
hybrid (different originals on different providers) and replicated (an
additional verified copy). Media must keep their ID when they move to other
storage or gain a copy. Migration is a job with plan, space check, copy,
checksum, catalog commit and an explicitly allowed source cleanup; cancelling
or a restart must not lose data.

The catalog already allows several locations per asset, and reads choose a
present location on a root that is not offline.

## Decision

- **One mechanism for all four modes.** A *transfer* copies the originals of
  selected media, or of every medium of one storage root, into a managed root
  (folder or managed S3 storage):
  - *copy* adds a second location: replication;
  - *move* removes the source after the copy: migration;
  - selections per medium give hybrid storage; moving everything into a
    bucket, or out of one, gives only object storage or only local storage.
- **Plan from the catalog.** The SHA-256 of every original is known, so
  planning is a query and needs no job. For each medium it takes a readable
  source (present, root not offline, local folders first). Media already on
  the target and media without a readable copy are counted and left out.
  Target paths keep the source's relative path; taken names get a number
  as in imports, and names reserved by unfinished imports and transfers
  count as taken.
- **The import journal, per medium.** `planned -> staged -> published ->
  committed` (ADR 0030). The staged copy must match the *cataloged* SHA-256:
  a source that changed since it was cataloged fails instead of being copied.
  Publishing never replaces anything. The commit adds a location to the
  **same asset**, with the time of verification (`verified_at`), and the
  item's state in one transaction. Copies between kinds of storage go
  through a local file (ADR 0048).
- **Sidecars travel along.** The XMP sidecar of the source location (which
  other programs may have written into) is copied next to the target under
  the same naming; imgstow's marks are written into it afterwards as for
  every managed file (ADR 0038). A sidecar that cannot be copied is a
  warning, not a failure.
- **Moving deletes only what imgstow may delete.** After the commit, the
  source is deleted only if it is in managed storage and still has the
  cataloged size and time (`delete_managed_file`), together with its sidecar.
  Its location is then removed in one transaction with the item's state
  `cleaned`. Referenced storage is never changed: the medium keeps both
  copies (`kept`), as does a source that changed.
- **Crash-safe.** At the start, an interrupted transfer becomes *planned*
  again: staged copies are dropped, published ones are checked against the
  SHA-256 and committed when the transfer continues, and committed moves
  finish their cleanup. A crash after a deletion but before the location
  was removed finds the file gone and completes the cleanup.
- **Reads prefer local copies.** A medium with copies in a folder and in a
  bucket is read from the folder while it is online, and from the bucket
  while the folder is offline.
- **UI.** «Copy to storage…» for the selection, «Copy storage…» for a whole
  folder or bucket. The dialog shows the plan (media and bytes, already
  there, without a reachable copy), then progress and the outcome. «Move» is
  a separate choice with its consequences stated.

## Alternatives considered

- *A storage strategy per library that copies automatically* (for example
  every import also into a bucket). Wanted by the specification, but it
  needs rules for what may go to the cloud and for deletions. It builds on
  transfers and is left for later; for now every copy is started by the user.
- *Reusing the import tables.* An import has one source folder and creates
  assets; a transfer has many sources and adds locations. Separate tables
  keep both journals simple.
- *Server-side copies between buckets.* Faster within one service, but not
  across providers and not with the checks above. A later optimisation.

## Consequences

- A replicated medium is shown once, with all its locations in the details.
  Removing it from the library (purge) deletes every managed copy.
- Replication is not a backup: a deletion in imgstow removes all copies.
  Backups of catalog and originals remain a separate task (STO-03).
- Moves between two locations of the same storage (rename within a folder)
  are not offered; the target is always another root.
