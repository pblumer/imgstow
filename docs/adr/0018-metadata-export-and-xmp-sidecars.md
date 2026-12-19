# 0018 Metadata export with XMP sidecars in the export

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-04.4 (metadata-only part), LIB-04.2 (protected sidecar area for
  read-only sources), LIB-04.3 (atomic writes), CAT-05

## Context

LIB-04.4 asks for a metadata-only export, and later a full export, in documented and
versioned JSON, CSV and XMP formats, with a roundtrip test and no proprietary
container. LIB-04.2 asks for non-destructive metadata changes through the catalog and
standard XMP sidecars "where writable". For read-only sources it asks for sidecars
in imgstow's own protected area, made available as an export, and for telling the
user what was stored and what was not written back. Referenced folders are never
written (ADR 0004). Managed folders are written only through the import journal
(ADR 0016).

## Decision

- **The catalog is the source of truth.** Sidecars are generated from it when an
  export is made. They are not kept continuously beside the originals or in the data
  folder. The protected area is the export itself: a folder outside every library
  folder. Originals and existing sidecars are never touched.
- **Format `imgstow.export` version 1** (`docs/formats/export-v1.md`):
  - `manifest.json` with the format, library, counts and roots, plus the size and
    SHA-256 of every other file, read back from disk;
  - `assets.jsonl` (one medium per line, exact values);
  - `assets.csv` (one row per file, for spreadsheets);
  - `albums.json` and `smart_albums.json`;
  - `README.txt`;
  - one XMP file per file under `xmp/<folder>/<relative path>.xmp`.

  The types live in code (`ExportManifest`, `ExportAssetRecord`) and serialize and
  parse both ways. Unknown fields must be ignored by readers.
- **XMP content.**
  - Standard properties other programs read: `xmp:Rating`, `dc:subject` (leaf
    names), `lr:hierarchicalSubject` (paths with `|`). The capture time
    (`exif:DateTimeOriginal`, `photoshop:DateCreated`, `xmp:CreateDate`) is written
    only when it comes from the original's metadata.
  - imgstow's own values go in the namespace `urn:imgstow:xmp:1.0/`: favourite,
    pick/reject, albums, medium id and checksum.
  - Values are XML-escaped. Checks: xmllint for well-formedness; exiftool reads the
    files back and transfers them to a copy of the original.
- **Atomic and recoverable.**
  - The export is a durable job (`export`) with progress and cancel, written into
    `.imgstow-export-<id>.partial` inside the chosen folder.
  - Files are created new, never replaced. Sizes and checksums are taken after
    flushing.
  - When everything is written, the folder is renamed to
    `imgstow-export-<library>-<local time>`, adding `-2`, `-3` if the name is taken.
  - Cancel, failure or a crash removes the partial folder (at the next start for a
    crash). Only a folder named like a partial export can be removed.
- **Where it may be written.** The target folder must exist, lie within the server
  allow-list (`--media-root`) and not lie inside a folder of any library. Media in
  the trash are left out unless requested. There is one running export per library.
- **Telling the user.** The dialog says what is included (organisation, capture
  time, technical data, locations with checksums, XMP), what XMP carries for other
  programs, and that the photos themselves are not included and that originals and
  existing sidecars are not changed. Skipped sidecars appear as job warnings.
- **Job kinds.** Migration 0010 rebuilds `jobs` (and `job_issues`, as in 0008) for
  the kind `export`. This time the kind is not listed in a CHECK constraint: the
  application reads kinds strictly. New kinds therefore need no further table
  rebuild.

## Alternatives considered

- *Writing sidecars next to originals in managed folders now*: LIB-04.3 then needs a
  merge with existing sidecars, keeping unknown namespaces, and a conflict strategy.
  Imports do not carry sidecars yet. This is planned together with reading XMP
  (LIB-04.1).
- *Keeping a mirror of sidecars in the data folder, updated on every change*:
  double bookkeeping without a reader. The export produces the same files on demand.
- *ZIP archive*: one file is convenient, but it needs a new dependency and hides the
  sidecar layout. A folder is open and checkable file by file.
- *`xmp:Rating = -1` for rejects*: Lightroom's convention, but it would replace the
  stars. The flag stays in the imgstow namespace.

## Consequences

- An export is a dependable, checkable copy of the organisation. Applying an export
  to a library (matching media by checksum) is the next step for a full roundtrip.
  It is also the base for the full export, which adds the originals.
- Exports write outside storage roots. This is a new write path (threat model T-26):
  confined to a new folder below an allowed, non-library folder, with names
  validated as relative paths.

## Update 2026-12-19: full export and roundtrip

- Applying an export to a library is decided in ADR 0022.
- The full export is the same job with `include_originals`: `kind` `full`, a copy of
  every file under `originals/` in the library's folder layout, listed in the
  manifest with checksums read back from disk and compared with the bytes read from
  the original. Unreadable originals are skipped with a warning; a failed write ends
  the export and removes the unfinished folder. Format version 1 is kept: `kind`
  `full` is new, readers that know only `metadata` refuse it, and the new fields
  (`original`, `counts.originals*`) are optional.
