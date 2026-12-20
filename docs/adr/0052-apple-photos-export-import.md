# 0052 Import of Apple Photos exports: sidecars and Live Photos

- Status: Accepted
- Date: 2026-12-20
- Requirements: IMP-02 (Apple Photos exported folders; PhotoKit later),
  IMP-01 (import wizard), MED-01.3 (Live Photos), LIB-04 (XMP sidecars)
- Builds on: ADR 0021 (descriptive metadata), ADR 0030 (import journal),
  ADR 0038 (sidecars next to managed files), ADR 0045 (Live Photos)

## Context

Apple Photos exports media in two ways.

**«Export Unmodified Original»:**
- It gives the originals: HEIC or JPEG, the video of a Live Photo next to its photo under the same name, and RAW files.
- With «Export IPTC as XMP» it also writes a `<stem>.xmp` sidecar.
- A capture time or place changed in Photos, plus the title, caption and keywords, are only in that sidecar.
- Edits are written as `.AAE` files that no other program can apply.

**The «Export» of current versions:**
- It writes edited JPEG/HEIC/MOV files with the metadata embedded.

Before this ADR, a scan read sidecars in referenced folders, but an import copied only the media:
- the sidecars stayed behind;
- a changed time or place was lost;
- files were filed by their own time;
- a Live Photo's photo and video could land in different month folders, where they no longer pair.

PhotoKit (reading the Photos library directly on macOS) needs a native app with the user's permission. It is left for later (IMP-02 remains in progress).

## Decision

- **Sidecars come along.**
  - The sidecar a scan would read for a file (`<name>.xmp`, else `<stem>.xmp`) is recorded with the planned item (`import_items.sidecar_path`).
  - It is copied as `<target name>.xmp` next to the imported file when the file is entered in the catalog. This also happens for files completed after a restart.
  - The sidecar is read size-limited and must parse as XMP. It is written atomically through the storage port (ADR 0038) and never replaces a different existing file. Failures are warnings of the import job; the medium is imported anyway.
  - A `<stem>.xmp` belongs to every file of that stem, as in a scan: the photo and video of a Live Photo, or RAW and JPEG, each get a copy.
  - The location records the copied sidecar, so imgstow's later marks are merged into it (ADR 0038). Other programs' content stays.
- **Time and place from sidecars.**
  - The XMP parser also reads `exif:DateTimeOriginal` or `photoshop:DateCreated` (ISO 8601, with or without an offset) and `exif:GPSLatitude` and `exif:GPSLongitude` (`DDD,MM.mmk`, `DDD,MM,SSk` or decimal).
  - Only values from a sidecar are used. There they replace the file's values, like the descriptive fields do (a sidecar over the file).
  - Embedded XMP is ignored for these, because EXIF is authoritative in files.
  - New capture time source `xmp_sidecar`.
  - Scans apply the same rule to new or changed files. Existing catalog entries are not re-read.
  - The import's preview and target folders use the sidecar's time.
- **Live Photos stay together.**
  - The plan decides photos before videos.
  - A video with the folder and stem of a photo planned for copying goes into that photo's target folder, under the photo's target name with its own extension.
  - The catalog's pairing (same folder, same name) then finds the pair again.
  - When that name is taken, the next free name is used, and the pair does not form.
- **Not imported:** `.AAE` edit files (not media; no other program applies them). Albums are not part of an Apple export.
- **Preview:** the import shows how many files bring an XMP sidecar.

## Consequences

- An «Unmodified Original» export with XMP keeps Apple's changed time, place, title, caption and keywords, and its Live Photos.
- Sidecars from Lightroom, darktable or digiKam come along with any folder import in the same way. Their time and position (usually equal to the file's) take precedence.
- Edits made in Apple Photos are only available through the edited export, not as an editable recipe.
- Open: PhotoKit (macOS, native permission); people and albums from the Photos library; `.AAE` adjustments.

## Verification

- Domain test `parses_xmp_dates`; metadata test `apple_photos_time_and_place` (GPS forms, half positions dropped).
- Integration test `apple_exports_keep_their_sidecars_and_live_photos`:
  - the sidecar time and place;
  - the title;
  - sidecars next to the imported files;
  - a Live Photo whose photo time differs from the video, kept together and paired;
  - `.AAE` left out.
- Browser test `18-apple-export.spec.ts`: the preview line; the sidecar copied; the title in the details.
