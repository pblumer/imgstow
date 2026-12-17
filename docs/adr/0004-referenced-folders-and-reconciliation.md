# 0004 Referenced folders are read-only; reconciliation never deletes

- Status: Accepted
- Date: 2026-12-17
- Requirements: LIB-01.1, LIB-01.3, STO-01.1, CAT-02, CAT-03, SEC-01.1

## Context

Users point imgstow at existing photo folders, including external drives and NAS mounts
that may be offline. Losing or altering originals is the worst possible failure. The
specification requires in-place referencing, read-only originals by default and no
purge as a consequence of a failed scan.

## Decision

- A referenced folder is a `StorageRoot` with `access_mode = read_only`. The file system
  adapter opens originals read-only and has no write path in M0.
- Every access is confined: the root is canonicalized when added, every file path is
  canonicalized and must stay below it (symlink or `..` escape → `Forbidden`); a root
  that now resolves elsewhere is `Unavailable`. The walk does not follow links and
  skips hidden entries and OS/NAS system folders.
- Folder policy per host: the server only accepts folders below `--media-root`
  (allow-list); the desktop accepts any local folder chosen in the native dialog.
  Overlapping roots in one library are rejected.
- Scan = incremental reconciliation: stat match → unchanged (no hashing); otherwise
  stream SHA-256 and update the location; identity is kept on content change.
- Locations not seen are marked `missing` only after a complete walk of a root that is
  still reachable, and never when the walk was empty (an unmounted mount point looks
  empty). Nothing is ever deleted from the catalog by a scan.
- Problems per file are job issues (warning/error) and never abort the walk.

## Alternatives considered

- Import by copy into a managed library: planned (LIB-01 managed library), but not the
  default for existing collections.
- File watchers instead of scans: unreliable on network file systems; to be added as an
  optimization with periodic reconciliation as fallback (M1).

## Consequences

- Missing files stay visible as unavailable in the library timeline; folder views show
  present files only.
- A TOCTOU window exists between the confinement check and the open by an external
  tool (documented in `crates/storage`); acceptable because access is read-only.
