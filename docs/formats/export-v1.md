# Metadata export, format version 1

- Identifier: `imgstow.export`, `format_version` 1, `kind` `metadata` or `full`
- Written by: imgstow 0.1 (M1), ADR 0018
- Types in code: `crates/application/src/export.rs` (`ExportManifest`, `ExportAssetRecord`,
  `ExportAlbumRecord`)

A metadata export holds the organisation of one library. It does not include
the photos and videos themselves. Originals and sidecar files next to them are
never changed. The export is a plain folder, with no container format:

```text
imgstow-export-<library>-<YYYY-MM-DD-HHMMSS>/   local time of the export
  manifest.json
  assets.jsonl
  assets.csv
  albums.json
  smart_albums.json
  README.txt
  xmp/<folder>/<relative path>.xmp
```

The folder appears under this name only when it is complete. While it is being
written, it is the hidden folder `.imgstow-export-<id>.partial`, which is removed
if the export is cancelled, fails or is interrupted.

All text files are UTF-8. Times are RFC 3339 in UTC, except capture times, which are
local wall-clock times with a separate offset (see below). Identifiers are UUIDs
(version 7). Readers must ignore unknown fields; new fields may be added in the same
format version. Removing or changing the meaning of a field increments
`format_version`.

## manifest.json

| Field | Meaning |
| --- | --- |
| `format`, `format_version`, `kind` | `imgstow.export`, `1`, `metadata` (organisation only) or `full` (with a copy of every original under `originals/`) |
| `generator` | `imgstow <version>` |
| `created_at` | Start of the export (UTC) |
| `library` | `{ id, name }` |
| `include_trashed` | Whether media in the trash were included |
| `counts` | `assets`, `locations`, `albums`, `smart_albums`, `sidecars`, `sidecars_skipped`, `originals`, `originals_skipped` (0 in a metadata export) |
| `roots` | Folders of the library: `id`, `display_name`, `location` (absolute path on the exporting machine), `access_mode` (`read_only` referenced, `read_write` managed), `sidecar_folder` (folder below `xmp/`) |
| `files` | Every other file of the export (not the manifest itself): `path` (with `/`), `size`, `sha256`; sorted by path. Checksums are computed by reading the files back after they were written and flushed |

To check an export, compare the size and SHA-256 of every listed file.

## assets.jsonl

One JSON object per line and per medium, ordered by `id`.

| Field | Meaning |
| --- | --- |
| `id` | Medium id |
| `kind` | `image`, `raw` or `video` |
| `format` | `jpeg`, `png`, `heic`, `dng`, `mp4`, … |
| `capture` | `{ local, offset, source }`. `local` is `YYYY-MM-DDTHH:MM:SS` (wall clock); `offset` is `+HH:MM` or null if unknown; `source` is one of `exif_original`, `exif_digitized`, `container_creation`, `file_modified`, `cataloged` |
| `width`, `height`, `orientation` | Stored (sensor) size and EXIF orientation 1–8; displayed size swaps for orientations 5–8 |
| `duration_ms` | Videos |
| `camera_make`, `camera_model`, `lens_model`, `gps_latitude`, `gps_longitude`, `video_codec`, `audio_codec` | As read from the original |
| `rating` | 0 (unrated) to 5 |
| `favorite` | Boolean |
| `flag` | `none`, `pick` or `reject` |
| `tags` | Tag paths with `/` between levels, sorted |
| `albums` | Ids of the albums containing the medium (see `albums.json`) |
| `trashed_at` | When it was moved to the trash, or null |
| `revision` | Change counter of the medium |
| `locations` | Files of the medium: `root_id`, `relative_path` (with `/`), `size_bytes`, `sha256`, `presence` (`present`, `missing`), `sidecar` (path of its XMP file in this export, or null if none was written), `original` (path of the copy of the file in a full export, or null) |
| `edits` | Edited variants (from imgstow 0.1.0-beta.0; absent when there are none, and in older exports): `name` and `recipe`, the recipe in effect as the edit API takes it (ADR 0033, 0034, 0043). Their history and unedited variants are not exported |

## assets.csv

One row per file (a medium with two files has two rows). The file has a header row
and uses RFC 4180 quoting with CRLF line ends. Columns:

`asset_id, kind, format, capture_local, capture_offset, capture_source, width, height,
rating, favorite, flag, tags, albums, trashed_at, folder, relative_path, size_bytes,
sha256, presence`

`tags` and `albums` are joined with `; `. Albums are given as paths of names (`Ferien/Rom`).
A value that starts with `=`, `+`, `-`, `@`, a tab or a carriage return is written with a
leading `'`, so that spreadsheets do not run it as a formula. Use the JSON files for
exact values.

## albums.json

An array of `{ id, parent_id, kind, name, path, order, cover_id }`:

- `kind` is `album` (holds media) or `folder` (holds albums and folders);
- `path` joins the names from the top level down with `/`;
- `order` (albums, optional) lists the ids of the exported media in the album's manual
  order (ADR 0023); absent for folders, empty albums and exports before 2026-12-19;
- `cover_id` (albums, optional) is the medium chosen as cover, when one was chosen and
  is in the export.

Membership is recorded with the media (`assets.jsonl`, field `albums`).

## smart_albums.json

An array of `{ id, name, rule }`. `rule` is the smart album rule as used by the API
(`SmartRule` in `docs/api/openapi.json`). `import_sources` holds absolute source
paths of this computer's imports; applied to another library they are kept as they are
and match only imports from the same paths there.

## xmp/

There is one XMP sidecar per file of a medium. Its path is
`xmp/<sidecar_folder>/<relative path>.xmp`, so `IMG_1.jpg` gets `IMG_1.jpg.xmp`, the
naming of darktable and digiKam. Lightroom expects `IMG_1.xmp`; rename the file when
needed. To use a sidecar, copy it next to its original. Programs that read XMP then
show the values, and `exiftool -tagsfromfile IMG_1.jpg.xmp -xmp:all IMG_1.jpg` writes
them into a copy.

| Property | Content |
| --- | --- |
| `xmp:Rating` | Stars 1–5 (omitted when unrated) |
| `exif:DateTimeOriginal`, `photoshop:DateCreated`, `xmp:CreateDate` | Capture time with offset, only when it comes from the original's metadata (not from the file date or the time of cataloging) |
| `dc:subject` | Last level of each tag, without duplicates |
| `lr:hierarchicalSubject` | Full tag paths with `|` between levels |
| `imgstow:AssetId`, `imgstow:ContentSHA256` | Medium id and checksum of this file |
| `imgstow:Favorite` | `True` / `False` |
| `imgstow:Flag` | `pick` or `reject` (omitted for none) |
| `imgstow:Albums` | Album paths (bag) |

The `imgstow` namespace URI is `urn:imgstow:xmp:1.0/`. Rejected media are not written
as `xmp:Rating="-1"` (Lightroom's convention) because that would replace the stars;
the flag is kept in the imgstow namespace. A `|` inside a tag name cannot be told
apart from a level separator in `lr:hierarchicalSubject`; the JSON keeps the exact
path.

If a sidecar cannot be written (for example, two files whose names differ only by
letter case, exported to a file system that ignores case), it is skipped. The job
lists it as a warning, and its `sidecar` field is null.

## Not part of version 1

- The history of edits (undo and redo), unedited variants, edit presets
  (they have their own file, ADR 0037), people and places.
- Each account's own stars and favourites (ADR 0056): the export holds the
  shared marks of the library.

## Full export

With `kind` `full` the export also holds a copy of every file of every medium at
`originals/<sidecar_folder>/<relative path>`, in the folder layout of the library,
with the modification time of the original. The copies are listed in `files` with
size and SHA-256 read back from disk, like every other file, and the export fails if
a copy differs from the bytes read from the original. A file missing at the last
scan, not readable now (folder offline) or colliding with another name is skipped
and listed as a warning of the job; its `original` stays null. A file that changed
since the last scan is copied with its current content and listed as a warning: its
`sha256` in `assets.jsonl` is the catalog's, the one in `files` the copy's. Originals
are only read, never changed. The export needs as much free space as the library.

## Applying an export

An export can be applied to a library (ADR 0022): `POST
/api/v1/libraries/{id}/export-applications/preview` with `{ folder, mode }` shows
what would change, and `POST /api/v1/libraries/{id}/export-applications` with the
preview's `manifest_sha256` applies it as a job. imgstow first checks `manifest.json`
(format, kind, version) and the size and SHA-256 of `assets.jsonl`, `albums.json` and
`smart_albums.json`; a changed export is refused. Media are found by the SHA-256 of
their files, never by path. Marks, tags, albums, album folders, smart albums and
edits are only added; the trash is not applied. An edited variant is created
under its name; a variant of the same name (ignoring case) takes the export's
recipe if it is unedited, or always with `export_wins`, and otherwise keeps its
own. A recipe this imgstow cannot read (from a newer version) is left out with
a warning. Applying the same export twice changes
nothing.
