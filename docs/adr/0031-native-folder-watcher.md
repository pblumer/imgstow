# 0031 Native folder watcher

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-01.4, LIB-01.3, PERF-03

## Context

ADR 0026 added periodic reconciliation: a folder with automatic rescans is scanned
every 15 minutes to once a day. New photos copied into a folder therefore appear only
after the interval. LIB-01.4 asks for changes to be picked up automatically; the
operating systems report changes (inotify, FSEvents, ReadDirectoryChangesW), but not
on every file system (network shares often report nothing).

## Decision

- **`notify` (9.0.1, CC0)** in the storage crate, approved by the owner. The storage
  port gets `watch_root(root, sender) -> WatchHandle`: recursive, links not followed by
  the scan anyway; events in imgstow's work area (`.imgstow`, staging and marker) and
  pure access events are ignored; a lost event (queue overflow) counts as a change.
  Other providers answer `unsupported`.
- **Tied to "Rescan automatically".** Folders with automatic rescans that are online
  are watched; the set is updated every minute (settings, availability). A folder that
  cannot be watched is logged once and keeps its periodic rescans.
- **Quiet period, then an incremental scan.** After the last change a folder must be
  quiet for 5 seconds (copies arrive in bursts); then the usual scan starts (ADR 0003,
  unchanged files are skipped by size and time). A folder with a running job is tried
  again after another quiet period; a scan the user paused is left alone.
- The periodic reconciliation stays the safety net (missed events, network shares,
  changes while imgstow was not running).

## Alternatives considered

- **Polling with a short interval**: reads every folder entry each time; expensive for
  large libraries and still delayed.
- **Applying single events to the catalog**: renames and partial writes arrive in many
  forms per platform; the incremental scan already handles every case correctly.
- **Watching all folders, not only those with automatic rescans**: changes the catalog
  without the user having asked for automatic updates.

## Consequences

- Linux has a per-user limit of inotify watches (`fs.inotify.max_user_watches`, one per
  folder); a folder over the limit fails to be watched and falls back to the interval.
- Imports into a managed folder with automatic rescans trigger a rescan afterwards; it
  finds the copied files unchanged.
