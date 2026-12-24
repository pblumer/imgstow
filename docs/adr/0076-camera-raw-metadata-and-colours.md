# 0076 Camera RAW: metadata and colours

- Status: Accepted
- Date: 2026-12-24
- Requirements: MED-01.2, LIB-04.1, SEC-01.3

## Context

RAW files were cataloged, but never tested with a real file. A test with one real file for each of the eight formats showed two faults:

- EXIF was read from DNG only. The other formats got no capture time, camera, lens or position, and no warning. Such photos stood in the timeline at their file time.
- Thumbnails and viewer pictures of several cameras were much too dark. libvips 8.19 decodes RAW to linear Rec. 2020, and imgstow dropped the colour profile without converting the colours. The same fault made photos in Display P3, as phones take them, look pale. The editor and exports already converted.

## Decision

- **Metadata:** `crates/metadata/src/raw.rs` finds the EXIF data by content, not by file name.
  - DNG, CR2, NEF and ARW are TIFF files. ORF and RW2 are too, with a magic number of their own.
  - RAF holds a JPEG with the EXIF data. CR3 holds three TIFF blocks in Canon's metadata box.
  - `kamadak-exif` still parses the tags. There is no new dependency.
  - Of a TIFF-based file 4 MB are read first, and up to 512 MB only if the tags lie further back. Before, a DNG was read into memory as a whole. All sizes and box counts from the file are limited.
- **Existing libraries:** the metadata version rises to 3, so the next scan reads the metadata of unchanged files again, without hashing them.
- **Colours:** every photo is converted to sRGB before the profile is dropped. Cached pictures from before have another file name and are rendered again when they are next shown. If the original cannot be read, the old picture stays.
- **Tests with real files:** `scripts/fetch-raw-samples.sh` downloads one CC0 file per format, about 120 MB, from a fixed commit and checks their SHA-256. They are not part of the repository. CI tests metadata and pictures on Arch Linux. `release.yml` does the same with the media tools of the Windows installer and the macOS app. Synthetic containers and property tests of damaged files run everywhere.

## Alternatives considered

- **exiftool:** reads everything, but would be another program to ship and to start for each file.
- **LibRaw's automatic brightness in libvips (`auto-brightness`) and decoding at half size (`half-size`)**: with libvips 8.19.0 both gave white pictures for three of the eight files.
- **Showing the camera's embedded JPEG**: fast and with the camera's own look, and it would work with an old libvips. It would need code to find it in each format, and the viewer would differ from the editor. Left open.

## Consequences

- One camera per format is tested. Other cameras depend on LibRaw.
- Thumbnails may come from the camera's embedded picture, which libvips uses where it is large enough. The viewer and the editor show a neutral development, which can be darker or flatter than the camera's picture.
- Fujifilm X-Trans files take about five seconds to decode.
- libvips before 8.19 has no RAW loader of its own. With Debian 13's libvips 8.16, which the server image uses, ORF gives no picture and the NEF only one of 160 x 120; the other six samples work.
- After the update, thumbnails appear more slowly the first time they are shown.
