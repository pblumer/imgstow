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
    (see below).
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

### Converted previews (M3 step 2)

- **On demand, in the background.** The viewer asks for a preview
  (`POST /assets/{id}/video-preview`) when the original is not playable or
  the browser fails on it, polls its state (`queued`, `converting` with
  progress, `ready`, `failed`) and plays `…/video-preview/file` with byte
  ranges. The viewer offers «Cancel» and, after a failure, «Try again».
- **One conversion at a time.** Others wait in a queue and can be cancelled
  there before FFmpeg starts.
- **Limits.** VP9 at realtime speed (`-cpu-used 8`, constant quality 36),
  Opus 96 kbit/s stereo; longer edge at most 1280 pixels, never enlarged; two
  threads; `-max_pixels` on decode; at most 4 GiB of output; a time limit of
  eight times the duration (at least 2 minutes, at most 12 hours). Progress
  comes from `-progress pipe:1`; a cancel kills FFmpeg at once.
- **Checked result.** ffprobe must find a VP9 stream no larger than asked for
  and the duration of the original within half a second or 2 %. Only then is
  the hidden temporary file renamed into the cache.
- **Failures.** A content failure (FFmpeg or the check refuses) is remembered
  per generator like a failed thumbnail and shown until «Try again». A time
  limit or a missing tool is shown until the next attempt but never
  remembered; a cancel leaves nothing behind. A missing audio decoder gives
  a silent preview.
- **Cache.** Previews live with the thumbnails
  (`<cache>/<library>/thumbnails/<shard>/<sha256>-video-1280.webm`), count
  towards the cache budget and are evicted least recently used first.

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
- A long video takes a while to convert the first time; it plays at once
  afterwards. Conversions are not jobs in the history: they are a cache.
