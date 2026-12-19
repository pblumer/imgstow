# Media format support matrix

This page lists what imgstow does with each file format and how far that is
verified (MED-01). "Verified" means an automated test decodes a fixture in that
format on every CI run with the media tools installed (Arch Linux job). The
fixtures are synthetic files made by `tests/fixtures/generate.py`; they contain
no third-party content. Nothing is claimed for formats without such a test.

Every file, whatever its format, is cataloged and stays byte-identical: imgstow
never writes into originals. A file that cannot be decoded keeps its catalog
entry and gets a placeholder thumbnail with a notice instead of a crash.

## Photos

| Format | Extensions | Size and orientation | EXIF (date, camera, GPS) | Embedded XMP/IPTC | Thumbnail, preview | Edit, export source | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| JPEG | jpg, jpeg, jpe | yes, EXIF orientation applied once | yes | yes | yes | yes | Verified |
| PNG | png | yes | read when present (no fixture yet) | yes (iTXt XMP) | yes | yes | Verified |
| WebP | webp | yes, EXIF orientation applied once | yes | yes | yes | yes | Verified |
| TIFF | tif, tiff | yes, TIFF orientation applied once; 8 and 16 bits per channel, alpha | yes | sidecar only | yes | yes | Verified |
| HEIC/HEIF | heic, heif, hif | yes, rotation applied by the decoder | yes | sidecar only | yes | yes | Verified, needs libheif with an HEVC decoder (libde265) |
| AVIF | avif | yes, rotation applied by the decoder | yes | sidecar only | yes | yes | Verified |
| GIF | gif | yes | no (GIF has no EXIF) | sidecar only | first frame | first frame | Verified; animations are shown as their first frame and not played |

Edits are applied to a decoded copy. Exports are written as JPEG, PNG, TIFF or
WebP (ADR 0035), whatever the source format.

## Camera RAW

| Format | Extensions | Status |
| --- | --- | --- |
| DNG, Canon CR2/CR3, Nikon NEF, Sony ARW, Fujifilm RAF, Olympus ORF, Panasonic RW2 | dng, cr2, cr3, nef, arw, raf, orf, rw2 | **Unverified.** The files are cataloged, and decoding goes through libvips with LibRaw where it is available. No support is claimed until licensed samples per camera family are tested. |

## Videos

| Container | Extensions | Status |
| --- | --- | --- |
| MP4 (H.264, AAC) | mp4, m4v | Verified: duration, codecs, capture time, GPS, rotation, poster frame |
| QuickTime, Matroska, WebM, AVI | mov, mkv, webm, avi | Cataloged; read through ffprobe and ffmpeg, but not covered by a fixture yet (MED-01.3) |

The video codec and the audio codec are shown separately from the container.

## Tests

- `crates/metadata/tests/fixtures.rs`: `format_matrix_reads_size_orientation_and_capture_time`, plus the JPEG, PNG and AVIF tests.
- `crates/media/tests/render.rs`: `format_matrix_renders_thumbnails_and_edits`, `heif_family_png_and_bracket_names`, `jpeg_orientation_is_applied_exactly_once`, `video_poster_frame_respects_rotation`.
