# 0029 Integrity report

- Status: Accepted
- Date: 2026-12-19
- Requirements: OPS-01.3, SAFE-01, STO-01.2

## Context

Scans reconcile a folder with the catalog, but they change the catalog as they go
(new media, missing marks). OPS-01.3 asks for a reconciliation and integrity report
with safe repair suggestions that never deletes unknown files. A user who suspects a
failing disk, a wrong drive at a mount point or files moved by another program needs to
see what is wrong before anything changes.

## Decision

- **A read-only job per library** (`JobKind::Integrity`, `POST /libraries/{id}/
  integrity-checks`). It runs SQLite's `quick_check`, then per folder:
  - a folder that cannot be reached is reported (`offline`) and skipped;
  - a managed folder without its own identity marker (ADR 0027) is reported
    (`foreign_folder`) and skipped, since comparing another drive's files would report
    everything as missing;
  - every cataloged file is compared by size and modification time, as scans do
    (`missing`, `changed`); with `verify_content` its SHA-256 is compared as well
    (`damaged`: same size and time, other content, a sign of bit rot);
  - the folder is walked with its scan rules, and media files that are neither
    cataloged nor removed on purpose (ADR 0015) are reported (`unlisted`).
- **It changes nothing** apart from recording an unreachable folder as offline, as any
  access does. Findings go to `integrity_findings` (migration 0018), at most 20 000 per
  check; counts on the job cover all of them.
- **Suggestions, not repairs.** Every finding carries a suggestion: rescan, reconnect,
  restore from a backup, or the location of another known copy with the same content.
  Repairs stay the existing explicit actions (scan, import, trash); unknown files are
  never deleted.
- The job ends `succeeded` without findings and `completed_with_errors` with findings;
  problems that may cost data (catalog, foreign folder, missing, damaged) count as
  errors, the others as warnings. `GET /jobs/{id}/integrity-report` returns counts per
  kind and the findings (filterable by kind).
- The web client offers the check in Settings («Library check»), with content
  verification as an option, and shows counts, the first findings and a localized
  suggestion per kind; the status bar reports the outcome.

## Alternatives considered

- **Automatic repair** (marking missing, adding unlisted): that is what a scan does;
  the report exists to look before changing.
- **Hashing always**: reads every byte of a library (hours for videos); kept optional.
- **Report as a file**: harder to filter and to show; the API can be exported later.

## Consequences

- A check of a large library walks every folder once and stats every file; with content
  verification it reads all of them. It runs as a job and can be cancelled.
- Findings stay with their job and are removed with it.
