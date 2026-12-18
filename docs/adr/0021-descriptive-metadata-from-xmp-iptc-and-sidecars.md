# 0021 Descriptive metadata from XMP, IPTC-IIM and XMP sidecars

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-04.1 (read and normalize EXIF/IPTC/XMP: description, creator,
  tags, stars), LIB-04.3 (respect existing sidecars), LIB-03.3 (search)

## Context

imgstow read only EXIF and technical values. Photos that were described elsewhere
(Lightroom, darktable, digiKam, Capture One, a camera's IPTC presets) showed none of
it: no title, caption, keywords, creator or stars. These programs write XMP into the
file, XMP into a sidecar next to it, or the older IPTC-IIM block. Referenced folders
are read-only, so imgstow must read this data without ever changing it.

## Decision

- Read six normalized fields: title, description, creator, copyright, keywords and
  rating. Sources by precedence, field by field: an XMP sidecar, then XMP embedded in
  the file, then IPTC-IIM. Keywords are taken as a whole from the first source that
  has any. Hierarchical keywords (`lr:hierarchicalSubject`, `A|B|C`) become paths
  `A/B/C`.
- Embedded blocks are found in process by walking the container: JPEG APP1 (XMP) and
  APP13 (Photoshop resource 0x0404 = IPTC), PNG `iTXt` `XML:com.adobe.xmp`
  (uncompressed), WebP `XMP ` chunk. No pixels are decoded. XML is parsed with
  `quick-xml` (namespace-aware, any prefix) without DTD processing.
- IPTC text is UTF-8 when the coded character set (1:90) says so or when it is valid
  UTF-8, otherwise Latin-1, which is what older writers produce.
- Sidecars: `<name>.xmp` (darktable, digiKam) before `<stem>.xmp` (Lightroom,
  Capture One), either case, a regular file in the same folder. The scan stores the
  sidecar's path, size and modification time with the location; a sidecar that
  appears, changes or disappears makes the next scan read the metadata again
  without hashing the file. Sidecars are read through the storage port (confined to
  the root, at most 1 MiB) and never written.
- The values are kept apart from imgstow's own organisation (`assets.title` …
  `keywords`, `file_rating`). They are refreshed whenever the file or the sidecar
  changes and never overwrite ratings, flags or tags made in imgstow. The only
  exception is a medium's first cataloging: a rating of 1 to 5 in the file becomes
  the catalog rating, -1 becomes the reject flag. Keywords are not turned into tags
  automatically.
- Title, description, creator and keywords are part of the search document
  (ADR 0020). The details panel shows them with a note that they come from the
  file and are not changed by imgstow.
- Metadata version 2: existing catalogs read the metadata of every file again on
  the next scan (without hashing), so that the new fields are filled.

## Consequences

- Hostile input: no entity expansion (XXE), sizes, depth, value lengths and keyword
  counts are capped; a bad sidecar is a warning (threat model T-27).
- Not read yet: XMP inside HEIC/AVIF, TIFF, RAW and video files, compressed PNG
  `iTXt`, extended XMP in JPEG (only needed for packets over 64 KB), IPTC Core
  location fields, `photoshop:DateCreated` as a capture time source. Imports copy
  the medium only; sidecars on a memory card are not taken along.
- Writing sidecars (LIB-04.2/04.3, merge with unknown namespaces) and adopting
  keywords as tags are separate decisions for M2.
- The metadata export (ADR 0018) does not yet include these fields; the originals
  and their sidecars keep them.
