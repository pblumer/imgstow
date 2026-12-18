# 0022 Applying an export to a library

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-04.4 (roundtrip of the metadata export), CAT-06 (revisions),
  LIB-03.1/03.2 (albums, smart albums)

## Context

Format version 1 of the metadata export (ADR 0018, `docs/formats/export-v1.md`) holds
the organisation of a library: marks, tags, albums and smart albums, with the size
and SHA-256 of every file. It could be written but not read back. A roundtrip is
needed to move the organisation to a new catalog (new computer, a library rebuilt
from its folders, files that were renamed or reorganised outside imgstow) and to
restore it after a mistake.

The records cannot be imported by id or path. A new catalog has new ids, and paths
change when folders are moved or files are renamed. The originals are the only stable
link.

## Decision

- **Match by content.** A record matches the medium of the target library that has
  a file with the same SHA-256 as one of the record's files. If several media have
  that content (duplicates), the one with the record's own id wins, which settles the
  case of an export applied back to its library. Otherwise it is left out as
  ambiguous, and so is a second record matching a medium already claimed. Media not
  found are listed and skipped. Paths and names are never used for matching.
- **Check the export first.** `manifest.json` must name format `imgstow.export`,
  kind `metadata` and a version this build reads (a newer version is refused, not
  guessed). `assets.jsonl`, `albums.json` and `smart_albums.json` must match the size
  and SHA-256 in the manifest, so a changed or damaged export is refused before
  anything is planned. Files are read only from the chosen folder (no links, size
  caps), which must be within the server's folder policy.
- **Preview, then apply exactly that.** The preview plans everything without
  writing and returns counts and the manifest's SHA-256. Applying sends that checksum
  back; if the export changed in between, it is refused with a conflict. Applying
  plans again against the current library and runs as a job with progress, cancel and
  per-item issues.
- **Only add.** Tags, album members, albums, album folders and smart albums are
  added, never removed. The trash of the export is not applied. Albums are matched by
  name (ignoring case, like the catalog) under the same parent, parents first; an
  album and a folder with the same name are not merged. Smart albums are matched by
  name; one with the same name and another rule is left as it is. Folder references
  in smart album rules are mapped to the target library's folders by path, then by a
  unique display name; a rule that cannot be mapped is skipped.
- **Two modes for marks.** `fill` (default) sets rating, favourite and flag only
  where the library has none and reports disagreements; `export_wins` replaces them.
  Every change goes through the normal batch update with revisions (CAT-06): a
  medium changed in the meantime is reported, not overwritten.
- **Idempotent.** Applying the same export again changes nothing. An interrupted or
  cancelled application keeps what was applied and can simply be run again.

## Alternatives considered

- **Restore by id.** It would work only for the same catalog and would silently do
  nothing after a rebuild.
- **Match by path or name.** It breaks on renames and could attach marks to a
  different photo with the same name; content is unambiguous.
- **Mirror the export (remove what it lacks).** It would make a mistake in the export
  destructive. Adding only is safe, and removal stays an explicit user action.
- **Import XMP sidecars instead of the JSON.** XMP lacks album folders, smart albums
  and an exact tag path when names contain `|`; the JSON is the exact record.

## Consequences

- An export can move a library's organisation to another catalog with the same
  originals, also after renames and reorganisation.
- Matching needs the content checksums of the target library, which every scan
  already records. Media whose files were edited (other bytes) are not found.
- The library's own duplicates make a record ambiguous unless it carries the id of
  one of them.
- Format version 1 is unchanged; readers still ignore unknown fields.
