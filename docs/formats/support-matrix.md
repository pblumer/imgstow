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

One real file per format is tested (ADR 0076). The files are CC0 and not part of
the repository; `scripts/fetch-raw-samples.sh` downloads them. Other cameras of
the same format depend on LibRaw and are not tested.

| Format | Extensions | Tested camera | Date, camera, lens, GPS | Thumbnail, preview with libvips 8.19 | with Debian's libvips 8.16 (server image) |
| --- | --- | --- | --- | --- | --- |
| Adobe/Apple DNG | dng | iPhone 12 Pro | yes | Verified | yes |
| Canon CR2 | cr2 | EOS 350D | yes | Verified | yes |
| Canon CR3 | cr3 | EOS R (C-RAW) | yes | Verified | yes |
| Nikon NEF | nef | D40 | yes | Verified | only 160 × 120 pixels |
| Sony ARW | arw | NEX-3 | yes | Verified | yes |
| Fujifilm RAF | raf | X-T1 (X-Trans) | yes | Verified, about 5 s per picture | yes |
| Olympus ORF | orf | C-5050Z | yes | Verified | no picture |
| Panasonic RW2 | rw2 | DMC-GF1 | yes | Verified | yes |

"Verified" means checked on every CI run (Arch Linux) and, with the media tools of
the Windows installer and the macOS app, for every release. The Debian column was
checked once by hand. XMP inside RAW files is not read; sidecars are.

## Videos

Container and codecs are read separately (ffprobe). Every video gets a poster
frame. The details say how a video is played (ADR 0042) and name codecs for
which the installed FFmpeg has no decoder.

| Container | Codecs in the fixture | Duration, codecs, capture time | Poster frame | Playback | Status |
| --- | --- | --- | --- | --- | --- |
| MP4 (mp4, m4v) | H.264 / AAC, also with rotation, GPS and 10-bit H.264 | yes | yes, rotation applied | original; converted preview when the browser fails (10 bits) | Verified |
| QuickTime (mov) | H.264 / AAC with Apple creation date and offset | yes | yes | original (served as MP4) | Verified |
| WebM (webm) | VP9 / Opus | yes | yes | original | Verified |
| Matroska (mkv) | HEVC / AAC | yes | yes | converted preview (WebM, VP9/Opus) | Verified, played in Chromium |
| AVI (avi) | MJPEG / PCM | yes | yes | converted preview (WebM, VP9/Opus) | Verified |

Other codecs in these containers are read when the installed FFmpeg decodes
them; they are not covered by a fixture. A truncated or unreadable video stays
cataloged with a placeholder and cannot be played. Other containers are not
read, even under a video extension: FFmpeg opens videos only as local files
with the MP4/MOV, Matroska/WebM and AVI demuxers (ADR 0046). A file named
`.mp4` that is a playlist, a concat list, a photo, text or noise is cataloged
and refused, and so is a video whose frames exceed 8192 × 8192 pixels.

Every decodable video can be exported with its edit (ADR 0044) as MP4
(H.264/AAC), WebM (VP9/Opus) or WebM (AV1/Opus), each offered only when the
installed FFmpeg has the encoders (`libx264`/`aac`, `libvpx-vp9`/`libopus`,
`libsvtav1`/`libopus`). The export matrix is verified for every available
format from the MKV fixture and from the AVI fixture (muted, shrunk); a video
that cannot be decoded is listed as not exported.

## Live Photos and Motion Photos

| Kind | Recognised by | Shown as | Status |
|---|---|---|---|
| Live Photo (JPEG or HEIF with MOV/MP4) | same name in the same folder, video at most 6 s | one medium, «Play motion» plays the video (original or converted preview) | Verified with a JPEG + MOV pair |
| Motion Photo (JPEG with MP4) | XMP `GCamera:MotionPhoto` with `Container:Directory`, or `GCamera:MicroVideo` with `MicroVideoOffset`; MP4 checked at the announced place | one medium, the video copied into the cache on first play | Verified with a Motion Photo 1.0 JPEG; MicroVideo by unit test |
| Motion Photo in HEIF, Samsung trailer | — | still photo | Not supported yet (ADR 0045) |

## Tests

- `crates/metadata/tests/fixtures.rs`: `format_matrix_reads_size_orientation_and_capture_time`, plus the JPEG, PNG and AVIF tests.
- `crates/media/tests/render.rs`: `format_matrix_renders_thumbnails_and_edits`, `heif_family_png_and_bracket_names`, `jpeg_orientation_is_applied_exactly_once`, `video_poster_frame_respects_rotation`, `video_format_matrix_renders_poster_frames`.
- `crates/metadata/tests/fixtures.rs`: `video_format_matrix_reads_container_and_codecs`.
- `tests/integration/tests/video.rs`: `the_format_matrix_is_played_from_originals_or_marked_for_conversion`, `converted_previews_play_what_browsers_cannot`, `conversions_queue_cancel_fail_and_retry`, `video_exports_convert_with_the_edit_and_list_failures`, `video_exports_report_progress_and_keep_nothing_when_cancelled`.
- `crates/media/tests/render.rs`: `converted_previews_are_vp9_webm_and_can_be_cancelled`, `video_exports_apply_the_recipe_in_every_available_format`.
- E2E `tests/e2e/specs/14-video.spec.ts`: MOV from the original, MKV converted and played in Chromium, export from the editor and the grid.
- `crates/media/tests/robustness.rs` and `tests/integration/tests/video_robustness.rs`: hostile files and fake tools (ADR 0046).
- `crates/metadata/src/motion.rs` unit tests, `tests/integration/tests/video.rs`: `live_and_motion_photos_are_one_medium`; E2E `tests/e2e/specs/15-motion.spec.ts`.
