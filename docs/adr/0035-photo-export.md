# 0035 Export of edited photos

- Status: Accepted
- Date: 2026-12-19
- Requirements: EDIT-01, QA-04, NFR "no accidental change of originals"

## Context

The specification asks for exports as JPEG, PNG, TIFF and WebP with size,
quality, colour profile, target folder and metadata options (including removing
GPS), a preview for name conflicts that never overwrite, and that originals are
never the default target. Preview and export must look the same (ADR 0033). The
M2 gate asks for a real export file.

## Decision

- **Same engine as the preview.** An export decodes the original at full
  resolution (orientation applied once, sRGB), applies the recipe with the
  render engine of ADR 0033 and only then shrinks the picture to the requested
  long edge, by area averaging in the same Rust pipeline (exact for any factor,
  never enlarging). `vips thumbnail` is not used for this step because it
  reduces 16-bit pictures to 8 bits. libvips only encodes (`vips copy`).
- **Formats.** JPEG (quality, optimised Huffman tables), WebP (quality), PNG
  (compression 6) and TIFF (LZW with horizontal predictor), the last two also
  with 16 bits per channel. Every file embeds the sRGB profile and nothing else
  (`strip`): no EXIF, so no camera serials, thumbnails or GPS are carried over by
  accident.
- **Metadata as a sidecar, on request.** Instead of embedding, an XMP sidecar
  `<name>.xmp` is written next to each picture: rating, keywords (the file's own
  and tag leaves, plus `lr:hierarchicalSubject`), capture time when it comes from
  the original's metadata, title, description, creator and copyright. The GPS
  position is only written when asked for. Embedding XMP into the four formats is
  left for later; it needs format-specific writers.
- **Which edit.** Each item may name a variant; otherwise the most recently
  changed variant of the photo is used, and the unedited picture when there is
  none. Videos are skipped with a note.
- **Never over a file.** The pictures go into a new folder
  `imgstow-photos-<library>-<local time>` inside a chosen folder that must lie
  outside every library folder (the rule of metadata exports, ADR 0004). The
  folder is written under a hidden `.imgstow-export-<id>.partial` name and
  renamed when complete; cancelled, failed and crash-interrupted exports are
  removed (the recovery of metadata exports covers both kinds). Within an export
  names are made unique per stem, case-insensitively (`IMG_1.jpg`,
  `IMG_1-2.jpg`), so picture and sidecar always pair up. Because the target
  folder is always new, a conflict with an existing file cannot arise and no
  conflict preview is needed.
- **A job.** A photo export is a job of kind `photo_export` with progress,
  cancellation and one warning per skipped medium; it shares the `exports` table
  (column `kind`: `metadata` or `photos`) and its history.

## Consequences

- The exported pixels equal the editor preview's at the same size, apart from
  the resampling of the preview's decode (documented in ADR 0033) and
  compression.
- Without sidecars, exported pictures carry no metadata at all. Users who want
  metadata inside the file need a tool such as ExifTool until embedding exists.
- A full-resolution export needs memory for the float image (about 12 bytes per
  pixel, up to the 64 MP limit of ADR 0033); exports run one picture at a time
  within the thumbnail concurrency limit.
