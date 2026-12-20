# 0051 Google Takeout import

- Status: Accepted
- Date: 2026-12-20
- Requirements: IMP-03 (Google Takeout: multi-part archives, safe
  extraction, JSON sidecars, albums, repeats in album folders), IMP-01
  (import wizard), QA-06 (property tests of untrusted input)
- Builds on: ADR 0030 (import journal), ADR 0041 (property tests)

## Context

Google Takeout is the way to migrate a whole Google Photos library. The
Library API no longer lists a whole library since March 2025, so the
Picker API only covers a selection.

A Takeout export arrives as one or more archives (`takeout-…-001.zip`, `…-002.zip`, or `.tgz`). Unpacked, it holds:
- `Takeout/Google Photos/` (localized, for example `Google Fotos`);
- year folders (`Photos from 2019`) and one folder per album;
- a JSON file per medium with capture time, position, description, favourite and trash state;
- a `metadata.json` (localized) per album with its title.

The same medium appears in its year folder and again in every album folder.

Several things are hard:
- The archives are untrusted, and can be large or crafted (zip slip, zip bombs, links).
- The JSON names follow rules that changed over the years:
  - `.json`, then `.supplemental-metadata.json`;
  - names cut to 51 characters;
  - the counter of a repeated name moves (`IMG(1).jpg` ↔ `IMG.jpg(1).json`);
  - edited copies (`-edited`, localized) share the original's JSON;
  - the video of a Live Photo shares the photo's JSON.

The specification asks that matching never relies on the file name alone when names collide, and that ambiguities are shown.

## Decision

- **Recognised, not chosen.** The import wizard keeps its folder source. When the folder holds Takeout archives (`takeout*.zip`, `.tgz`, `.tar.gz`), or an extracted export (the folder, its `Takeout` folder or its Google Photos folder), the import becomes a Takeout import.
  - An export is recognised by JSON files with `photoTakenTime`.
  - Uploads from the browser stay ordinary imports.
- **Safe, staged extraction** (crate `imgstow-takeout`) into `<data>/imports/<import>`, as part of the plan job.
  - Only regular files below `Takeout/` that are media or JSON are written.
  - Entry paths are checked part by part: no absolute paths, no `..`, `.`, drive letters, backslashes or control characters; depth and length are bounded.
  - Links, devices and directories in the archive are never created.
  - Every file is created new below imgstow's own folder and placed without replacing anything.
  - Sizes are bounded per file: 64 GiB for media, 1 MiB for JSON. Bytes are counted while writing, so a header that lies is caught.
  - A ZIP entry that expands more than 200 times beyond its compressed size, above 16 MiB, is refused. For `.tgz`, the whole stream is checked the same way.
  - All parts together stay within the free space minus 1 GiB, and within 2 million entries.
  - Refused entries are listed as warnings of the plan job. Unreadable archives and an exceeded budget stop the plan; nothing is copied.
  - The same path in several parts is kept once when the content is equal. Different content is kept as `name [part N].ext` and reported.
  - The extraction folder is removed when the import is finished, discarded or its plan failed, and at start for imports that are over.
- **Sidecars matched per folder.**
  - All naming rules are tried for each medium: supplement, any cut of it, the moved counter, edited suffixes in 17 languages, and the name without its extension.
  - A name cut to fewer than 30 characters never counts as a match.
  - When several JSON files fit, the `title` inside them (the original name) decides.
  - A medium whose JSON still cannot be told apart is imported without one and counted as *ambiguous*.
  - Renamed media are found by `title` alone. A Live Photo's video takes the photo's JSON when its stem matches the photo's title.
  - Unknown JSON is ignored; it is never an error.
- **The file wins; the JSON fills gaps.**
  - Capture time: the file's own time first, then `photoTakenTime` (new capture time source `takeout`, shown in the system's time zone, like a file time), then the file time. The plan's target folders use the same order, so extracted files are not filed by their extraction date.
  - Position from `geoData`, else `geoDataExif`; 0/0 means none.
  - Description when the file has none.
  - What the JSON said is kept per planned item (`import_takeout`), so a continued copy uses it too.
- **Trash, favourites, albums.**
  - Media in the Google Photos trash are not planned, only counted.
  - Repeats in album folders are duplicates within the import (same SHA-256). Their album membership is kept through the content.
  - After the copy, the media this import added become favourites when Google said so. Album folders become albums: an album of the same name at the top level is reused, otherwise one is made.
  - This uses the ordinary changes (revisions, audit, live updates). Media already in the library before keep their marks and albums.
- **Preview.** The import shows how many archives were extracted, how many media have JSON data, how many were ambiguous, and the albums, favourites and trashed media.

## Consequences

- A full Google Photos migration works offline from the downloaded archives. The extracted copy needs about as much free space as the archives, and only until the import is over.
- New third-party crates: `zip` (MIT, deflate only), `tar` (MIT OR Apache-2.0), `flate2` with `zlib-rs` (already in the tree), and their dependencies `constant_time_eq`, `typed-path`, `filetime`.
- Shared albums, comments, people, edits stored by Google and the "archived" state are not taken over. The Picker API (selective import with OAuth) is a later step of IMP-03.
- The time zone of `photoTakenTime` is not in the export. The instant is exact, but the wall-clock time follows the system's zone.

## Verification

- `imgstow-takeout` unit tests:
  - every naming rule;
  - ambiguity and decision by title;
  - zip slip, zip bomb and budget refusal;
  - links in TGZ;
  - repeats across parts;
  - detection of archives and extracted exports.
- Property tests (QA-06): accepted entry paths stay below the destination; JSON and names never make the parser panic; a match is always one of the given JSON files.
- Integration test `takeout_archives_are_imported_with_their_sidecars`:
  - two ZIP parts;
  - an unsafe entry;
  - a trashed medium;
  - JSON time, position and description;
  - the file's own time winning;
  - favourite and album (existing album reused);
  - the extraction folder removed.
- Browser test `17-takeout.spec.ts`: an extracted export is recognised; the preview counts; album and favourite after the import.
