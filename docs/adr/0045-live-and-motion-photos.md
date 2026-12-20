# 0045 Live Photos and Motion Photos

- Status: Accepted
- Date: 2026-12-20
- Requirements: MED-01.3 (Live Photos and Motion Photos grouped and played,
  original components kept), LIB-02.5 (viewer), LIB-03.6 (trash)

## Context

Phones store a few seconds of video with a photo in two ways. An iPhone
writes a Live Photo as two files with the same name: a HEIC or JPEG and a
short MOV. Android cameras write a Motion Photo as one JPEG with an MP4
appended and announced in the XMP. Shown naively, a Live Photo is two media
in the timeline and a Motion Photo is a still. The specification asks to
group and play them while keeping every original component as it is.

## Decision

- **Live Photo pairs by name and length.** A video of at most 6 s and a JPEG
  or HEIF photo in the same folder whose names differ only in the extension
  (case and Unicode form ignored) are a pair. A video pairs only when exactly
  one photo has its name and no other video claims that photo. Apple's content
  identifier is not needed for this rule and is not read yet.
- **Both stay assets.** The video keeps its own asset, file, metadata, poster
  and playback (original or converted preview, ADR 0042), and points to its
  photo (`assets.paired_photo_id`). Every listing, count and folder count
  leaves it out; the photo's summary says `motion: live` and its details
  name the video. Pairs are found again after every scan and import, so a pair
  dissolves when the photo is gone, and the video shows up on its own.
- **The video follows its photo.** Moving the photo to the trash, restoring
  it and removing it from the catalog do the same with its video. Files are
  never touched.
- **Motion Photos are read from the XMP and checked.** Motion Photo 1.0
  (`GCamera:MotionPhoto` with a `Container:Directory` item of semantic
  `MotionPhoto` and its `Length`) and the older MicroVideo
  (`GCamera:MicroVideo` with `GCamera:MicroVideoOffset`) give the length of
  the video at the end of the file. It is believed only when an MP4 `ftyp`
  box starts exactly there; the length is stored with the photo
  (`motion: embedded`).
- **Embedded videos are copied into the cache.** On first play, the bytes are
  copied (checked again, at most 256 MiB) into the thumbnail cache through a
  temporary file and served with byte ranges from
  `GET /assets/{id}/motion-video`. They count towards the cache budget. The
  JPEG is only read.
- **Viewer.** A small «Live» badge on the tile; in the viewer «Play motion»
  (key `m`) plays the video over the photo and returns to the photo at its end
  or on «Stop motion».

## Alternatives considered

- *Merging the two files into one asset with two locations.* Would break the
  rule that a location is a copy of the same content, and every video feature
  (posters, previews, export) would need a second path.
- *Pairing by Apple's content identifier only.* Most reliable for iPhone
  files, but needs reading QuickTime and MakerNote fields for every file;
  name and length catch the usual case. It can tighten the rule later.
- *Extracting embedded videos during the scan.* Doubles the cache for photos
  that are rarely played; extraction on demand costs one copy at first play.

## Consequences

- A short video that happens to share its name with a photo in the same folder
  is shown as that photo's motion; it is still listed in the photo's details
  and plays there.
- Motion Photos in HEIF (newer Pixel phones) and Samsung's own trailer format
  are not recognised yet; they stay stills.
- An embedded HEVC video plays only where the browser decodes HEVC; the
  viewer says when it cannot.
