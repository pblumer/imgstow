# 0028 Deleting files from managed folders

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-03.6, CAT-05, SAFE-01, STO-01.2

## Context

ADR 0015 made removing a medium "for good" a catalog operation: the files stay, and
scans leave them out while they are unchanged. That is right for referenced folders,
which imgstow must never change. Managed folders (ADR 0016) are different: imgstow
copied the files there, and a library that can only grow leaves the user to delete
files by hand and to keep the catalog in step. LIB-03.6 asks to keep removal from an
album, from the catalog and from storage apart, to confirm explicitly and to show the
effect on copies.

## Decision

- **Only on explicit request, only in managed folders.** "Remove for good" and "Empty
  trash" take `delete_files` (default false). The confirmation shows how many files in
  managed folders would be deleted and their size, and how many copies in referenced
  folders stay; the option is unchecked by default. The retention purge never deletes
  files: it has no confirmation. Referenced folders are refused by the storage adapter
  as well (`forbidden`).
- **Only the cataloged file.** Before a file is deleted, the managed folder must carry
  its own identity marker (ADR 0027), and the file must still have the size and
  modification time the catalog recorded (the change detection of scans, ADR 0004). A
  changed file is kept; a missing one counts as gone. The path is resolved without
  following a link in place of the file; a link is never followed or deleted.
- **Journal first.** Every file is written to `file_deletions` as `planned` before it is
  touched and closed as `deleted`, `gone`, `kept` or `failed`. Media are removed from
  the catalog after their files: a medium with a `failed` file stays in the trash, so
  nothing is lost silently and the removal can be repeated. Rows still `planned` at
  start (the process stopped in between) are closed as `failed`; the medium is still
  in the trash and a repeated removal finds the file deleted (`gone`) or deletes it.
  The journal is readable at `GET /libraries/{id}/file-deletions`.
- Deletion runs in the request, like the catalog removal: it is a stat and an unlink per
  file, without hashing, so thousands of files take about a second.
- The result counts files deleted, kept and failed; the web client reports them, a
  failure as an error with the note that the media stay in the trash.

## Alternatives considered

- **Verifying the content hash before deleting**: as slow as reading every file again
  (videos), so it would need a background job, while size and time already guard
  against deleting a file another program replaced or edited.
- **Moving files to the system trash**: platform specific and not available without a
  new dependency; the journal and the explicit confirmation make the step reviewable.
- **Deleting with the retention purge**: convenient, but deletes files without anyone
  confirming at that moment.
- **A background job per removal**: needed only with hashing; stat and unlink are fast.

## Consequences

- The storage capability `delete` is true for managed folders.
- Empty date folders (`2024/05`) stay after their last file is deleted.
- The excluded-file records of ADR 0015 are still written for removed media; for a
  deleted file they are harmless.
