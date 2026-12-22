# Backing up and restoring imgstow

This guide is for the people who run imgstow: the desktop app or a server.
It covers:
- what a backup holds;
- how to make one, check it and restore it;
- who is responsible for which copy.

Decision: ADR 0061.

## Who backs up what

imgstow keeps two kinds of data, and they are backed up separately.

| Data | Where | Backed up by |
| --- | --- | --- |
| **Catalog**: libraries, folders and buckets, ratings, flags, favourites, tags, albums, smart albums, edits, presets, accounts, members, personal marks, share links, settings | `catalog.sqlite3` in the data directory | an imgstow backup (this guide) |
| **Originals**: your photos and videos, and the XMP sidecars beside them | referenced folders, managed libraries, buckets | you, with the tools for that storage (disk backup, NAS snapshots, bucket versioning or replication), or a copy into other storage with transfers |
| S3 credentials | `secrets/` in the data directory | nobody: enter them again after a restore |
| Thumbnails and previews | `cache/` in the data directory | nobody: made again from the originals |
| Sessions | in the catalog | nobody: everybody signs in again |

An imgstow backup without the originals restores the organisation, not the
pictures. A copy of the originals without a catalog backup restores the
pictures, but loses the ratings, albums and edits. You need both.

**3-2-1.** Keep three copies of what matters, on two kinds of storage, with
one of them in another place. A backup folder on the same disk as the catalog
protects against mistakes, but not against a broken disk, theft or fire. Copy
backup folders to another disk and to another place, for example:
- an external disk kept elsewhere;
- a second machine;
- an encrypted cloud backup.

**Encryption.** imgstow does not encrypt backups. A backup holds password
hashes, private metadata and, through file names and places, a picture of
your life. Keep the backup folder on an encrypted disk, or use a backup tool
that encrypts. The backup folder and its files are readable only by the user
running imgstow (`0700`/`0600`).

## Making a backup

**In the interface.** An administrator opens **Settings → Backup**, enters a
folder and chooses **Back up now**. The page then shows:
- the new backup folder;
- its size;
- the number of rows;
- the SHA-256 of the catalog snapshot.

You can back up while imgstow is in use: the snapshot is consistent.

Allowed folders:
- the desktop app: any local folder;
- the server: folders below a `--backup-root` (environment `IMGSTOW_BACKUP_ROOT`, comma-separated for several) or below a `--media-root`. Prefer a backup root of its own, so that backups are not mixed with photos.

**Over the API.** Send `POST /api/v1/backups` with `{"target": "/srv/imgstow-backups"}`, as an administrator. This suits a scheduled job, for example with `curl` and a session cookie.

**With Docker Compose.** The example mounts `IMGSTOW_BACKUPS` (default:
`./backups` next to `compose.yaml`) at `/backups` and sets
`IMGSTOW_BACKUP_ROOT=/backups`. In the interface, enter `/backups`. The
folder on the host must be writable for uid 10001:

```sh
sudo install -d -o 10001 -g 10001 -m 700 /srv/imgstow-backups
```

Each backup is a folder `imgstow-backup-YYYYMMDD-HHMMSS` with:
- `catalog.sqlite3`: the snapshot.
- `manifest.json`: the imgstow version, the time, size and SHA-256 of the snapshot, its schema version, the rows of every table and what is not included.

Old backups are never deleted by imgstow. Remove the ones you no longer need
yourself.

## Checking a backup

A backup can be checked at any time, also on another machine, without
changing anything:

```sh
imgstow-server check-backup /srv/imgstow-backups/imgstow-backup-20261221-101500
# Docker:
docker compose run --rm --no-deps imgstow check-backup /backups/imgstow-backup-20261221-101500
```

The check:
- compares the snapshot with the size and SHA-256 in the manifest;
- runs SQLite's integrity check;
- compares the rows of every table with the manifest;
- refuses a backup from a newer imgstow.

## Restoring

Restoring creates a **new** data directory. It never writes over a catalog.

1. Stop imgstow: `docker compose stop imgstow`, or stop the service or the app.
2. Restore into a new, empty folder:

   ```sh
   imgstow-server restore /srv/imgstow-backups/imgstow-backup-20261221-101500 --data-dir /srv/imgstow-data-restored
   ```

   The restore checks the backup as above, then:
   - copies the snapshot;
   - opens the catalog, which applies the migrations of this imgstow version;
   - ends all sessions;
   - checks the integrity and the rows again.

   It stops with a message, and leaves no catalog behind, if anything does not match.
3. Start imgstow with the new data directory (`--data-dir`, or `IMGSTOW_DATA_DIR`).
4. Make sure the originals are where the catalog expects them. Referenced
   folders and managed libraries keep their paths. On another machine, mount
   them at the same paths, or use the same `--media-root` and volumes.
5. Sign in. Old sessions are gone.
6. For every S3 storage, open its rules in the sidebar and enter the
   credentials under **Credentials**. Until then the storage cannot be read.
7. Scan the folders to compare them with the disk. The **integrity check**
   (Settings) lists missing or changed files. Thumbnails are made again when
   they are needed.

**With Docker Compose**, restore into a new volume and switch to it:

```sh
docker compose stop imgstow
# A new volume takes owner and mode of /data from the image (uid 10001, 0700).
docker run --rm -v imgstow_imgstow-data-restored:/data -v /srv/imgstow-backups:/backups:ro \
  imgstow-server:local restore /backups/imgstow-backup-20261221-101500 --data-dir /data
```

Then point the `imgstow-data` volume in `compose.yaml` to
`imgstow_imgstow-data-restored` (as an external volume) and run
`docker compose up -d`. Keep the old volume until the restored server works.

**On another machine** the steps are the same:
1. Install the same or a newer imgstow.
2. Restore the backup.
3. Make the originals available at the same paths.

A backup from a newer imgstow is refused. Update first.

### The desktop app

The desktop app checks and restores backups with its own program, on every platform. It writes a report to the file you name, because on Windows the app has no console.
- **Linux:** `imgstow-desktop`.
- **Windows:** `C:\Program Files\imgstow\imgstow-desktop.exe`.
- **macOS:** `/Applications/imgstow.app/Contents/MacOS/imgstow-desktop`.

To restore:
1. Quit imgstow.
2. Rename the app's data folder, for example to `imgstow.desktop-old`. The folders are listed in [desktop.md](desktop.md#where-the-data-is). The restore never writes over a catalog.
3. Check the backup, then restore it into the app's data folder:

   ```sh
   imgstow-desktop --check-backup /path/to/imgstow-backup-20261221-101500 check.json
   imgstow-desktop --restore /path/to/imgstow-backup-20261221-101500 restore.json
   ```

   An optional last argument names another data folder.
4. Start imgstow. Then follow steps 4 to 7 above: make the originals available, enter the S3 credentials, and scan.

Each report holds `"ok": true` or the reason it failed. Keep the old folder until the restored app works.

## Testing a restore

A backup you never restored is a hope, not a backup. Now and then:
1. Run `check-backup` on the newest backup copy, the one in the other place.
2. Restore it on a spare machine or into a temporary folder, and start imgstow with `--bind 127.0.0.1:0` on it.
3. Sign in and look at a few albums, ratings and edits.

The automated tests do the same on every change:
- `a_backup_restores_into_a_new_installation` makes a backup through the API, then:
  - refuses a changed snapshot;
  - refuses to write over a catalog;
  - restores into a new data directory;
  - compares the media, ratings, tags and albums seen by a new server.
- `a_restored_catalog_gets_its_s3_credentials_again` checks that a restored S3 storage works once its credentials are entered.
- `a_backup_from_postgres_restores_into_a_new_database` does the same with the catalog in PostgreSQL.

## A catalog in PostgreSQL

A server with `IMGSTOW_DATABASE_URL` keeps its catalog in PostgreSQL (ADR 0063). Backups work the same way, from the settings or `POST /api/v1/backups`. The catalog file in the backup folder is then `catalog.pgdump`:
- It is a `pg_dump` archive in the custom format.
- It is taken from one snapshot, so it and the row counts of the manifest describe the same state.
- It holds no sessions.

The server needs the PostgreSQL client programs (`pg_dump`, `pg_restore`), version 16 or newer. They are found on `PATH` or in `IMGSTOW_PG_BIN`. Their version matters in two ways. `pg_dump` must not be older than the database server. `pg_restore` must not be newer than the server it restores into, so a restore with newer client programs is refused before it starts. The password goes to them in their environment, never on a command line.

To restore, stop the server first, then:

```sh
# A new, empty database (the role may create databases), sorted by bytes:
IMGSTOW_DATABASE_URL=postgres://imgstow:…@db/photos_restored imgstow-server create-database
# The backup into it, in one transaction; then sessions ended and rows compared:
IMGSTOW_DATABASE_URL=postgres://imgstow:…@db/photos_restored imgstow-server restore /backups/imgstow-backup-…
```

The restore never writes into a database that already has tables. If it fails, the database stays empty. Then point the server's `IMGSTOW_DATABASE_URL` at the restored database. Its data directory comes as on SQLite: a new, empty one is fine, and S3 credentials are entered again.

Snapshots of the database server itself are the operator's tool and are not replaced by this.
