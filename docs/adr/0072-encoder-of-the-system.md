# 0072 MP4 export with the encoder of the system

- Status: Accepted
- Date: 2026-12-23
- Requirements: VID-01.2 (convert, export), LEG-02 (distributable native tool builds)
- Builds on: ADR 0044 (video export), ADR 0069 (packaging)

## Context

The Windows and macOS installers will bring their own FFmpeg. The owner decided that it contains LGPL parts only, so it has no x264. Until now MP4 needed `libx264`, and such a build would offer WebM only. MP4 with H.264 is the format that plays almost everywhere.

Windows and macOS have an H.264 encoder of their own, which FFmpeg can call without GPL parts.

## Decision

- **A format can have several video encoders.** The first one the installed FFmpeg has is used. MP4 takes `libx264`, then `h264_mf` (Media Foundation, Windows). Whoever has an FFmpeg with x264 gets the same result as before.
- **Settings of Media Foundation.** It has no CRF. The three quality levels are `-rate_control quality` with `-quality` 85, 70 and 50. Hardware encoding is off, so that results do not depend on the graphics card.
- **Checks stay the same.** Every exported file is checked with ffprobe as before (ADR 0044).
- **When MP4 is not available**, the message names `libx264` as the missing encoder.
- **VideoToolbox (macOS)** follows with the macOS build.

## Consequences

- The quality levels of the two encoders are close in meaning, not equal in file size or picture.
- Windows N has no Media Foundation unless its Media Feature Pack is installed. FFmpeg still lists the encoder there, so MP4 is offered and the export fails with a message.
- CI exports MP4 with `h264_mf` on Windows in all three qualities.
