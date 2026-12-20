# 0042 Video playback from originals or converted previews

- Status: Accepted
- Date: 2026-12-20
- Requirements: MED-01.3 (video containers and codecs, missing decoders
  reported), VID-01.1 (playback with compatible previews), VID-01.3 (ffmpeg
  under control), LEG (distribution build of FFmpeg)

## Context

A video file is a container (MP4, MOV, MKV, WebM, AVI) holding streams in
codecs (H.264, HEVC, VP9, AV1, MJPEG; AAC, Opus, PCM). Browsers and the
desktop's web view play only some pairs: H.264, VP9 or AV1 with AAC or Opus
in MP4 or WebM play almost everywhere; HEVC, MJPEG, PCM audio and the MKV and
AVI containers mostly do not. Until M2 the viewer streamed MP4, MOV and WebM
originals and showed the poster frame for everything else.

The installed FFmpeg may also lack a decoder: distribution builds differ, and
the build imgstow will ship must be LGPL-only (license inventory). A video
whose codec cannot be decoded must be reported as such, not fail silently.

## Decision

- **Container and codec decide together.** `video::video_info` maps the
  container and the probed video and audio codec names to one of three modes:
  - `original`: H.264, VP9 or AV1 (video) with AAC, MP3, Opus or FLAC (audio)
    in MP4 or MOV, or VP8, VP9 or AV1 with Opus or Vorbis in WebM. The
    original is streamed with byte ranges. MOV is served as `video/mp4`,
    which it is compatible with.
  - `converted`: every other decodable video. It gets a converted preview
    (step 2 of M3).
  - `unavailable`: the video codec has no decoder, or the file could not be
    read as a video (no codec known). The poster or a placeholder is shown.
- **Decoders are detected, not assumed.** At start the renderer reads
  `ffmpeg -hide_banner -decoders` and keeps the codec names with a software
  decoder; hardware wrappers (CUDA, QSV, AMF, V4L2 and the like) do not count,
  as the hardware may be absent. A codec without a decoder is listed in the
  details («No decoder installed for: hevc»). When the list cannot be read,
  nothing is reported missing.
- **The browser has the last word.** A profile the rule cannot see (for
  example H.264 with 10 bits) may still fail in a browser; the viewer then
  falls back to the converted preview instead of showing an error.
- **Converted previews are WebM with VP9 and Opus.** Both codecs are
  royalty-free, their encoders (libvpx, libopus) are BSD-licensed and part of
  an LGPL-only FFmpeg build. H.264 would need x264 (GPL), which the
  distribution build must not contain. Every target browser and web view
  plays VP9 in WebM.

## Alternatives considered

- **Play every original and catch errors.** Leaves the user with a black
  player for MKV/HEVC and no reason; the conversion would start late.
- **H.264 previews.** The most compatible format, but only with x264 (GPL) or
  platform encoders that differ per machine.
- **Store the pixel format and profile in the catalog** to rule out 10-bit
  H.264 ahead of time. Needs a migration and a rescan of existing libraries;
  the browser fallback covers the case.

## Consequences

- The details show how a video is played and which codecs lack a decoder.
- MOV originals with browser codecs now play (they were served as
  `video/quicktime`, which some browsers refuse).
- The decoder list depends on the installed FFmpeg; tests check it against
  the fixtures of the format matrix.
