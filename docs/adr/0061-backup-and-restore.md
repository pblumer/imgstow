# 0061 Backup and restore of the catalog

- Status: Accepted
- Date: 2026-12-21
- Requirements: OPS-01.1 (guided backup of catalog and configuration, restore on another machine, credentials kept apart), OPS-01.2 (verified restore tests, documented responsibilities, 3-2-1)
- Builds on: ADR 0002 (SQLite catalog, `VACUUM INTO`), ADR 0029 (integrity report), ADR 0047 (S3 credentials beside the catalog), ADR 0054 (accounts and sessions), ADR 0058 (server, Docker)

## Context

Everything people do in imgstow lives in the catalog:
- libraries, folders and buckets;
- ratings, flags, favourites and tags;
- albums, smart albums, edits and presets;
- accounts, members, personal marks and share links;
- settings.

Until now the only advice was "stop the server and copy the data directory". That copy has several problems:
- It includes credentials and sessions.
- Its thumbnail cache can be many gigabytes.
- Nothing checks it, so a broken copy shows up only on the day it is needed.

The originals are not in the catalog and stay where they are: in referenced folders, managed libraries and buckets.

## Decision

**A backup is a folder of its own** named `imgstow-backup-YYYYMMDD-HHMMSS`. It holds two files:
- `catalog.sqlite3`, a consistent snapshot written with `VACUUM INTO` while the server runs;
- `manifest.json`, with:
  - the format version and the imgstow version;
  - the time;
  - the snapshot's size and SHA-256;
  - its schema version (last migration);
  - the rows of every table;
  - what the backup leaves out.

The folder is `0700` and both files are `0600`, because the catalog holds password hashes and private metadata.

**What a backup leaves out, on purpose:**
- S3 credentials (`secrets/`). They are kept apart and entered again after a restore.
- Sessions. Their rows are not counted, and a restore ends them all.
- Thumbnails and previews. They are made again from the originals.
- The originals. People back them up with the tools for their storage, or copy them into another storage with transfers (ADR 0049).

**Where backups go.** An administrator chooses a folder on the machine of the service.
- Allowed are the backup roots (`--backup-root`, `IMGSTOW_BACKUP_ROOT`) and the folders the folder policy allows (media roots).
- In the desktop app any local folder is allowed.
- Only administrators may write a backup (`POST /api/v1/backups`, route rule `ServerAdmin`).

**Writing a backup.** The snapshot is checked with SQLite's integrity check before the manifest is written. A failed backup removes its folder. Each backup is recorded in the audit log.

**Restoring is offline and never overwrites.** Restoring runs with the server stopped:
- `imgstow-server check-backup <folder>` checks a backup and changes nothing.
- `imgstow-server restore <folder> --data-dir <new folder>` restores it.

Before anything is copied, the restore checks:
- the manifest format;
- the snapshot's size and SHA-256;
- that the schema is not newer than this build;
- SQLite's integrity check;
- that every table of the manifest has its rows.

The target must not hold a catalog yet. After copying, the restore:
- opens the catalog, which runs newer migrations;
- ends all sessions;
- checks integrity and the row counts once more.

On failure it removes the copied catalog.

**Guided in the interface.** Settings → Backup (administrators only):
- explains what is in a backup and what is not;
- explains the 3-2-1 rule;
- writes the backup;
- shows its path, size, row count and SHA-256, and the restore command.

## Alternatives considered

- **Copy the whole data directory.** This copies credentials and the cache, and the copy is not checked. It is still documented for updates, but not as the backup.
- **Restore through the API, into the running server.** The server would have to swap its open catalog, sessions and jobs underneath people who are working. A stopped server and a new data directory are simpler to get right. They also cannot destroy the current catalog by mistake.
- **Encrypted backups.** The spec asks for them only "soweit implementiert". Building our own encryption is ruled out (no self-made crypto). People who need encryption put the backup folder on an encrypted disk or use an encrypting backup tool. A later version may add age or similar.
- **Credentials in the backup, encrypted with a recovery key.** This adds key handling for a few S3 keys that are easy to enter again. It may come with encrypted backups.
- **Backup as a job.** `VACUUM INTO` of even a large catalog takes seconds, and a synchronous request keeps the interface simple. A job kind would need a schema change for little gain.

## Consequences

- A backup is small: catalog only, no cache.
- A backup can be checked at any time, also on another machine, with `check-backup`.
- A restore proves its result with sizes, hashes and row counts.
- After a restore, everybody signs in again and S3 roots need their credentials, which the interface asks for.
- Thumbnails are made again on demand.
- A backup from a newer imgstow is refused with a clear message. An older backup is migrated forward.
- Backups next to the catalog do not survive a broken disk. The 3-2-1 responsibility stays with the people running imgstow, and the interface and docs say so.

## Update (2026-12-22)

The desktop app checks and restores backups itself:
`imgstow-desktop --check-backup <backup> <report>` and
`--restore <backup> <report> [<data folder>]`, by default into the app's
data folder, which must not hold a catalog yet. `imgstow-server` ships only
for Linux, so without this, people on Windows and macOS could back up but
not restore. Reports are files because a window app on Windows has no
console.
