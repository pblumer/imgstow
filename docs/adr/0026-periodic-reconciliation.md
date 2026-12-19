# 0026 Periodic reconciliation of referenced folders

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-01.4, LIB-01.3, PERF-05

## Context

LIB-01.4 asks for manual rescans, file watchers where reliable and periodic
reconciliation as the fallback. File system events are not reliable everywhere imgstow
is used: network shares (SMB/NFS) and many NAS mounts deliver no or partial events,
removable drives come and go, inotify has per-user watch limits that a folder tree of
100,000 photos can exceed, and events are lost while the application is not running.
A scan is already incremental and cheap for unchanged files (size and time check,
ADR 0004), so running it regularly is the dependable base.

## Decision

- **An interval per folder** (`storage_roots.auto_scan_minutes`, 5 to 10080 minutes, or
  NULL for manual scans only), set with `PUT /folders/{id}/auto-scan` and in the
  folder's «Scan rules» dialog (off, every 15 minutes, hourly, every 6 hours, daily).
- **A scheduler in the host** checks once a minute. A folder is due when its newest scan
  started at least the interval ago, or it was never scanned. It is not started when a
  scan of the folder runs or is paused (the user stopped it on purpose); a failed attempt
  (for example a drive that is offline) is retried after the next interval, not every
  minute. Due scans are ordinary scan jobs: they show up in the status bar and history,
  can be paused, resumed and cancelled, apply the folder's filter rules and mark files
  missing only after a complete walk of a reachable folder (ADR 0004).
- The scheduler starts with the host (server and desktop) and stops with it. Missed
  intervals while the application was closed lead to one scan at the next check, not
  one per missed interval.

## Alternatives considered

- **Native file system events first** (the `notify` crate: inotify, FSEvents,
  ReadDirectoryChangesW): faster reaction on local disks, but a new dependency and
  unreliable on the network and removable storage that photo libraries often live on.
  It can be added later on top of this fallback (events only trigger an earlier scan of
  the affected folder); that needs a dependency decision.
- **A global interval for all folders**: simpler, but a NAS share and a local folder
  need different rhythms, and some folders should never be scanned automatically.
- **Scheduling by `last_scan_at`**: only set by successful scans, so an offline folder
  would be retried every minute.

## Consequences

- Changes made by other programs show up after at most the interval, without user action.
- Automatic scans use the same worker limits as manual scans (ADR 0025); a large
  folder with a short interval spends its time in stat calls, which is cheap.
