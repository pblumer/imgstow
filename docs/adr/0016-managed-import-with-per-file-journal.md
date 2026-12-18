# 0016 Managed folders and imports with a per-file journal

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-01.2, IMP-01, CAT-05, LIB-03.5, CAT-06, PERF-03

## Context

Until now imgstow only referenced folders read-only (ADR 0004). LIB-01.2 adds a managed
library: an import copies media into storage that imgstow organizes, with a traceable
layout (for example year/month/original name) and collision detection. IMP-01 asks for
a wizard with a dry run and a preview of counts, sizes, types, duplicates, conflicts
and planned operations. Copying is the default, sources are never deleted, large
imports run as durable, resumable jobs, and a repeated import does not create
duplicates. CAT-05 requires an intent/journal protocol with staging, verification,
commit, recovery and cleanup, because storage and database have no common atomic
commit. Data may only be shown as usable after successful verification.

## Decision

- **Managed folder.** A managed folder is a storage root with `access_mode =
  read_write`. It must be empty, or new inside an existing folder; it must not overlap
  another root and must lie within the server allow-list. imgstow does not mix its
  files with existing ones. A hidden work area `.imgstow/staging` holds copies in
  progress; scans skip it like every hidden folder. Capabilities report `write` for
  managed roots, and never `delete`. The file system adapter refuses writes below
  read-only roots.
- **Two durable stages, two jobs.**
  1. *Plan* (`import_plan` job, the dry run). It walks the source and computes the
     SHA-256 and the capture time of each file (the scan's metadata path). It then
     records an `import_items` row per file, with the action `copy` (with a target
     path), `duplicate` (same content already in the library, also in the trash, or
     earlier in this import) or `error` (unreadable). Nothing is written to storage.
     The preview shows counts by kind and format, sizes, renamed files, duplicates,
     problems and the first planned operations.
  2. *Copy* (`import` job). It works through the plan. A cancelled or interrupted copy
     returns the import to `planned`, and "Continue" resumes it.
- **Layout.** The target path is `layout folder / original name`. The layouts are
  year/month (default), year/month/day, year, or one folder, all by local capture
  time. A taken name gets a number before the extension: `IMG_1 (2).jpg`. A name counts
  as taken when the catalog knows it (same collision key, so names that differ only by
  case or Unicode form collide), when an unfinished import has reserved it, when this
  plan has reserved it, or when a file (or a case variant of it) exists on disk. A
  name taken between plan and copy is resolved at copy time. No file is ever
  replaced.
- **Per-file journal (CAT-05).** `import_items.state` moves through `planned → staged
  → published → committed` (or `skipped` / `failed`):
  - *staged*: the source is copied with `create_new` to `.imgstow/staging/<uuid>.part`.
    The copy keeps the modification time and is flushed (`fsync`). The SHA-256 of
    the bytes read must equal the planned one; otherwise the source changed after
    the preview and the file fails without effect. The staged file is then read back
    and must match as well.
  - *published*: the staged file is moved to its target without replacing anything (a
    hard link that fails if the target exists, then removing the staging name). File
    systems without hard links fall back to checking first and renaming. The folder
    is flushed.
  - *committed*: asset, location and the journal state are written in one catalog
    transaction. Only now is the medium visible.
- **Recovery at start.** A running plan wrote nothing; its items are dropped and the
  import is marked failed (discard and plan again). For a running copy, every
  unfinished item is brought to a consistent state:
  - A leftover partial staging file is removed.
  - A staged copy is removed, and the item is planned again.
  - A published file is hashed again. If it matches, it is entered in the catalog.
    If it is missing or different, it is left untouched and the item is planned
    again under a free name.

  The import returns to `planned` with a message, and the copy can be continued.
- **Idempotency.** Before each copy, the item is checked again for its content in the
  library. A repeated import plans every known file as a duplicate. A scan of the
  managed folder finds the copies already cataloged. Scans and imports of the same
  root cannot run at once (one active job per root).
- **Source untouched.** The source is resolved and policy-checked like a referenced
  folder, but it is never stored as a root and only read. Overlapping source and
  target are refused.

## Alternatives considered

- *Copy straight to the target path*: simpler, but a crash leaves a partial file under
  its final name, which a scan would catalog. Staging plus verification keeps
  half-written files invisible.
- *One transaction or job record per import instead of per file*: recovery would have
  to re-check every file. The per-file state makes recovery exact and cheap. Usually
  only the file in progress at the crash needs work.
- *`renameat2(RENAME_NOREPLACE)` / platform calls*: atomic without hard links, but
  needs platform-specific or `unsafe` code (the workspace forbids it). Hard links give
  the same guarantee where available; the fallback is documented as a residual risk.
- *Planning and copying in one job*: fewer steps, but no preview before any write,
  which IMP-01 requires.
- *Moving instead of copying*: never by default (IMP-01); deleting sources may follow
  later only as an explicit, confirmed option.

## Consequences

- The managed folder is a normal storage root: folder tree, timeline, trash, albums
  and smart albums work unchanged. Removing media for good still only changes the
  catalog (ADR 0015). Deleting files in managed storage needs its own journal steps
  and is not part of this decision.
- Migration 0008 rebuilds `jobs` for the new job kinds, and `job_issues` with it, so
  foreign keys stay enforced inside the migration transaction. A first version that
  only deferred the key checks failed on a real catalog (SQLite counts the violations
  of the dropped table and never recounts them); a migration test now covers jobs with
  issues.
- The plan keeps one record per source file in memory while it is being decided (at
  most 500'000 files per import).
- Not yet covered: drag and drop and browser upload, camera/phone volumes beyond
  "choose the folder" (MTP/PTP), automatic retry with backoff for single files, and a
  verification job that re-hashes managed files later.
