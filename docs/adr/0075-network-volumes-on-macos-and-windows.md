# 0075 Recognising network volumes on macOS and Windows

- Status: Accepted
- Date: 2026-12-24
- Requirements: CAT-07

## Context

A SQLite catalog on a network share can be damaged: locks and the order of writes are not reliable there. imgstow therefore refuses a data folder on a network file system, but until now only on Linux and for UNC paths on Windows. Mapped Windows drives and macOS volumes were thought to need platform calls, which `unsafe_code = "forbid"` excludes.

## Decision

- **macOS:** `statfs` through `rustix`, in safe code. A volume without the flag `MNT_LOCAL` is refused. `rustix` is already linked, so there is no new package.
- **Windows:** no call of its own. The data folder is made canonical before the check, and Windows resolves a mapped drive letter to its share (`\\?\UNC\server\share`). The existing check for UNC paths then applies. Drive letters made with `subst` for a local folder stay allowed.
- **Real shares in CI:** macOS mounts an NFS export of its own machine, Windows maps a share of its own machine to a drive letter. On both, opening a catalog there must fail and write nothing.

## Alternatives considered

- **A list of network file system names on macOS**, as on Linux: it would miss third-party file systems. The flag comes from the system, and SQLite uses the same one to choose its locking.
- **`GetDriveType` on Windows**: needs unsafe code or a wrapper crate and says nothing that the canonical path does not.

## Consequences

- An existing catalog on a macOS network volume no longer opens. The message names the folder and the kind of volume. The way out is to copy the data folder to a local disk while imgstow is closed.
- macFUSE volumes count as network volumes on macOS unless they are mounted with the option `local`, even if their data is on this machine.
- Only the catalog's data folder is affected. Media folders on network shares work as before.
