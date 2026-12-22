# 0044 Video export and conversion

- Status: Accepted; MP4 also with the encoder of the system since ADR 0072
- Date: 2026-12-20
- Requirements: VID-01.2 (convert, export), VID-01.3 (argument lists, cancel,
  time limits, resource limits, verified output), EDIT-01 (non-destructive)

## Context

Videos can be trimmed, turned, flipped and muted as recipes (ADR 0043), but
the result existed only as a preview in the browser. Users need files: a clip
to send, a phone video in a format a TV plays, a smaller copy. The original
must never change, conversions take long and must be cancellable, and the
FFmpeg on a machine may lack encoders: imgstow's own builds carry an LGPL-only
FFmpeg without x264 (ADR 0042), a system FFmpeg often has it.

## Decision

- **Three formats, offered by the encoders present.** MP4 with H.264 and AAC
  (`libx264`, `aac`), WebM with VP9 and Opus (`libvpx-vp9`, `libopus`), WebM
  with AV1 and Opus (`libsvtav1`, `libopus`). The encoders are read once from
  `ffmpeg -hide_banner -encoders`; `GET /video-formats` lists every format
  with its availability and missing encoders, and the dialog offers only
  available ones and names the others. A request for an unavailable format is
  refused (503) before anything is written.
- **Settings.** Size as the longer edge after turning (original, 2160, 1080,
  720, 480; never enlarged, even sizes), quality as three constant-quality
  levels per codec (CRF), sound kept or left out; a recipe that mutes wins.
  Always 8-bit 4:2:0 for players, first video and first sound track, no
  subtitles, no metadata of the original.
- **The recipe is applied by FFmpeg.** Accurate seek to the clip's start and
  `-t` for its length, the recipe's turns and flips after the display
  rotation (the filters of the edited posters), then the scaling.
- **A job like the photo export.** The export shares the exports table, the
  hidden `.partial` folder renamed when complete, the crash recovery and the
  history with metadata and photo exports (`kind = videos`; the table is
  rebuilt to widen its CHECK). One export per library at a time. Videos are
  converted one after another with up to eight threads (half the cores).
  Progress counts thousandths of videos (`discovered` = videos × 1000), fed
  from FFmpeg's `-progress` output twice a second, so a long video moves the
  bar.
- **Checked output.** Each file is checked with ffprobe: the chosen codecs, a
  sound track exactly when wanted, at most the size asked for, the clip's
  length within 0.3 s or 3 %. A file that fails is removed and listed as a
  problem with its reason; the export goes on with the next video.
- **Limits and cancel.** FFmpeg runs with an argument list, `-max_pixels`,
  a time limit of thirty times the clip (5 min … 24 h) and is killed when the
  job is cancelled; a cancelled export removes its partial folder and keeps
  nothing.
- **Retry.** The dialog offers to export again only the videos that failed,
  with the same settings, into a new folder.

## Alternatives considered

- *Copying streams without re-encoding for trims.* Cuts only at keyframes, so
  clips would start early and turns would need re-encoding anyway; left for
  later as an explicit "fast, keyframe-exact" option.
- *Hardware encoders (VAAPI, NVENC, VideoToolbox).* Faster, but their
  availability, quality settings and failure modes differ per machine; the
  software encoders give the same result everywhere. They can be added behind
  the same format list.
- *A separate table for video exports.* Would duplicate folder handling,
  history and crash recovery.

## Consequences

- Exports are slow on large videos (AV1 especially); the dialog says so and
  shows progress per video.
- Builds with the LGPL FFmpeg offer WebM only; H.264 appears when the user
  points imgstow at an FFmpeg with x264.
- Hardware acceleration and stream copy remain open as later options.
