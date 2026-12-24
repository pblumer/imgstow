# 0027 Checks before writing to storage

- Status: Accepted
- Date: 2026-12-19
- Requirements: STO-01.2, SAFE-01, CAT-05, LIB-04.4

## Context

STO-01.2 asks for checks of free space, permissions, volume identity and mount or
offline state. Writing happens in two places: imports copy into a managed folder
(ADR 0016) and exports write into a folder outside the library (ADR 0018). The worst
case is a managed folder on an external drive that is not connected: its mount point
is an empty folder on the system disk, and an import would fill the system disk with
the library and mix it up with the real one later. Until now the staging step created
the work area with `create_dir_all`, so it would have done exactly that.

## Decision

- **Identity marker**: a managed folder holds `.imgstow/root-id` with its storage root
  id, written atomically when the folder is set up. Before an import is started the
  folder must be reachable, and the marker must name this root. A missing work area
  (empty mount point) or a marker of another root (another drive or library mounted
  there) refuses the import (`unavailable`) and marks the folder offline; a later
  successful check marks it online again. Folders set up before the marker existed
  have the work area but no marker; they are adopted and the marker is written
  (audited).
- **No implicit work area**: staging no longer creates `.imgstow` itself; only the
  staging subfolder inside an existing work area may be created. This also protects a
  copy that is already running when the drive goes away.
- **Write probe**: a small file is created and removed in the managed folder or the
  export folder before writing starts, so that a read-only mount or missing permission
  is reported before the job, not per file.
- **Free space**: the volume must have the bytes still to be copied plus a reserve of
  256 MB: for an import the planned copy size scaled to the files not yet committed,
  for a full export one present copy of every exported medium, for a metadata export
  only the reserve. Otherwise the start is refused (`conflict`) with the needed and the
  free amount. Free space is read with `statvfs` (through `rustix`, safe code) on Linux
  and macOS; Windows reports none yet and skips the check. *Update 2026-12-24: Windows
  measures it too, see below.*
- Running jobs still handle a full disk per file (the copy fails, the journal keeps the
  state, ADR 0016); the check before the start avoids most of these cases.

## Alternatives considered

- **Comparing device ids** (`st_dev`): changes between boots and mounts of removable
  drives and says nothing on network shares; the marker travels with the folder.
- **A marker for referenced folders**: they are read-only for imgstow; writing a file
  into a user's folder is not wanted. Their swapped-root detection stays as it is.
- **`fs4` or `sysinfo` for free space on all platforms**: new packages; `rustix` is
  already linked (through `tempfile`). Windows needs a platform call that the workspace
  only allows without `unsafe` through a further crate; left open.

## Consequences

- A managed folder copied or moved by the user keeps its marker; registering the copy
  as another managed folder is refused by the "folder must be empty" rule anyway.
- Exports and imports report missing space and permissions before they start.
- Windows has no free-space check until a safe platform binding is chosen.

## Update 2026-12-24: free space on Windows

- The owner approved the crate `fs4` (MIT OR Apache-2.0). It is compiled on Windows only
  and brings no further package; its call counts the user's quota. `sysinfo` does far more
  than needed, and an own FFI module would end `unsafe_code = "forbid"`.
- A volume that does not report its free space, as some network drives may, does not block
  writing: the check is skipped with a warning in the log.
- CI starts an import and an export on a virtual disk of 64 MB on Windows; both must be
  refused with nothing written. It also reads the free space of a mapped network drive.
