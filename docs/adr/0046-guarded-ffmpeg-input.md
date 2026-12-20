# 0046 Guarded FFmpeg input

- Status: Accepted
- Date: 2026-12-20
- Requirements: VID-01.3 (argument lists, limits, robustness), SEC-01.3
  (untrusted media), threat model T-16

## Context

FFmpeg and ffprobe read every video of a library, and those files are
untrusted. Until now, imgstow passed each file as `file:<path>` with
`-max_pixels`, thread limits, a time limit and a closed stdin (ADR 0003, 0042,
0044). FFmpeg still chose its demuxer by probing the content. A file named
`.mp4` could therefore be read as anything FFmpeg knows: an HLS playlist or a
concat list that names other files (read and copied into a preview or an
export), a JPEG, or one of the many rarely used demuxers. Current FFmpeg
refuses playlists without a playlist extension, but older or differently
configured builds do not, and the bundled tools of M7 must not depend on
that.

## Decision

- **One guarded input for every run.** FFmpeg and ffprobe open a cataloged
  video, and check a converted one, only through
  `imgstow_metadata::limits::ffmpeg_input`:
  `-protocol_whitelist file -format_whitelist mov,matroska,avi -i file:<path>`.
  Only the local file protocol is allowed, so no nested file, network or
  pipe URL can be opened. Only the demuxers of the cataloged containers are
  allowed (MP4/MOV, Matroska/WebM, AVI), so other content is refused before
  it is parsed.
- **The limits stay with the arguments.** The poster, preview and export
  argument lists are built by functions, and a unit test checks that each
  has the guard, the pixel limit, a thread limit, no stdin and its output
  named last.
- **A result ffprobe cannot read is an invalid result.** It is reported as
  "the converted video is not valid" (a content failure), not as a tool error.
- **Conversion time limits can be shortened.**
  `RenderTools::max_conversion_time` caps the duration-based limits. Tests use
  it to check that a hung conversion is killed. Operators can use it to bound
  conversions on slow machines.

## Alternatives considered

- *Forcing the demuxer from the extension (`-f mov`).* Refuses valid files
  whose extension does not match the container (an MP4 named `.mov`). The
  whitelist allows any of the supported containers.
- *Relying on FFmpeg's own checks.* They vary between versions and builds.
  The guard costs nothing and makes the behaviour the same everywhere.

## Consequences

- A container outside the list (MPEG-TS, MXF, FLV, …) is not read even if
  FFmpeg could decode it. Adding a container means adding its demuxer to
  `VIDEO_DEMUXERS` and a fixture to the format matrix.
- Robustness tests (`crates/media/tests/robustness.rs`,
  `tests/integration/tests/video_robustness.rs`) cover hostile files with the
  real tools and fake tools that hang, crash, flood their output, lie about
  success or report nonsense progress. The fake tools are shell scripts, so
  those tests run on Unix only.
