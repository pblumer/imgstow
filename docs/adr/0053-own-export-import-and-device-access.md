# 0053 Importing imgstow's own exports; no native MTP/PTP

- Status: Accepted
- Date: 2026-12-20
- Requirements: IMP-04 (own export manifests by schema version), IMP-01 (import wizard; MTP/PTP only after a proof of concept with real OS support, otherwise an honest fallback)
- Builds on: ADR 0018 (export format), ADR 0022 (applying an export), ADR 0030 (import journal)

## Context

A *full* imgstow export (`docs/formats/export-v1.md`, `kind` `full`) holds:
- a copy of every original under `originals/`;
- the organisation: marks, tags, albums and smart albums;
- a manifest with the size and SHA-256 of every file.

ADR 0022 applies such an export to a library that already has the media. Moving a library to another machine or catalog still meant two steps: an import of `originals/` as a plain folder, then applying the export. The plain import also checked nothing against the manifest and brought back media that were in the trash.

Phones and cameras speak MTP or PTP. Reading them natively would need:
- libmtp or libgphoto2 (LGPL);
- USB access rules on Linux;
- a kernel-driver conflict on macOS, where Image Capture holds the device;
- Windows Portable Devices through COM.

The operating systems already offer the device as files:
- Linux: GVfs/KIO mounts, for example `/run/user/<uid>/gvfs/mtp:host=…`;
- Windows: Explorer;
- iPhone: the DCIM folder through Windows, or an export from Image Capture or Photos on macOS;
- cameras and cards: mass storage.

## Decision

- **An export is an import source.** When the chosen folder holds `manifest.json`, the import reads the export as in ADR 0022: it checks the format, version and checksums of the manifest and of `assets.jsonl`, `albums.json` and `smart_albums.json`.
  - A *metadata* export (no media) is refused, with a hint to apply it to a library that has the media.
  - A *full* export imports its `originals/` folder.
  - The import remembers the manifest's SHA-256 and the exported library's name.
- **The manifest decides what is imported.**
  - The plan reads the export again and requires the same manifest.
  - An original is planned only when the manifest lists its path with the same SHA-256 the plan computed. Other files are errors of the plan and are never copied.
  - Media that were in the exported library's trash are left out and counted.
  - Everything else is an ordinary import: dry run, journal, verified copies, duplicates by content.
- **The organisation follows.** When the copy has finished, the export is applied in mode `fill` (ADR 0022) as its own job:
  - by content checksum;
  - only adding: marks only where the library has none, tags, albums and smart albums.

  If that cannot start, the import says so, and the export can be applied from the settings.
- **No native MTP/PTP in M4.** Devices are imported from the folder the operating system offers, as above. The import dialog says how.

  Native access may come after beta, if a proof of concept on all three systems shows it works without taking the device from the system's own tools.

## Consequences

- A library moves to another machine with one import: media, marks, tags, albums and smart albums.
- A tampered export is refused as a whole (manifest and organisation files). A planted or changed original is refused one by one.
- A consistent forged export (manifest recomputed) is imported as the user chose, like ADR 0022.
- Capture times come from the originals, as in every import. The export's own records are not used for them.
- MTP/PTP users depend on the OS mount. On macOS this means Image Capture or Photos first.

## Verification

- Integration test `a_full_export_is_imported_with_its_organisation`:
  - trashed medium left out;
  - planted original refused;
  - rating, favourite, tag and album applied in the following job;
  - metadata export refused.
- Integration test `an_export_is_applied_to_another_library_by_content` (ADR 0022) unchanged.
