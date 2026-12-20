# M3 exit report (Video)

Date: 2026-12-20. Gate from the specification (§15 M3): "original unchanged,
decode/probe/output validated, cancel/retry/resource tests". Scope: video formats
and playback, converted previews, video edits, video export and conversion, Live
Photos and Motion Photos, robustness of the FFmpeg paths. Evidence keys (L1, CI, E2):
[traceability.md](traceability.md).

**Result: the gate is met on Linux.** Every criterion has an automated test that runs
locally (Arch Linux, FFmpeg 9.1, libvips 8.19, `IMGSTOW_REQUIRE_MEDIA_TOOLS=1`) and in
CI. macOS and Windows run the core tests in CI without media tools, so the video
criteria are verified on Linux only (same deviation as at M0 to M2).

## Criteria

| Criterion | Evidence | Result |
| --- | --- | --- |
| Original unchanged | Integration (`tests/integration/tests/video.rs`): every test ends with a byte comparison of all originals: format matrix, previews, conversion queue, edits, export, cancelled export, Live and Motion Photos. **New:** `a_library_of_hostile_files_fails_cleanly` and `an_export_stuck_in_ffmpeg_is_stopped_and_retried` (`video_robustness.rs`), and `hostile_files_fail_cleanly` (media). E2E "originals are untouched" at the end of 14-video and 15-motion | Passes. Edits are recipes (ADR 0043), previews live in the cache, exports go to a new folder and never over an original (ADR 0044). The Motion Photo's video is copied out of the JPEG, which is only read (ADR 0045) |
| Decode/probe validated | Metadata `video_format_matrix_reads_container_and_codecs` (MP4, MOV, WebM, MKV, AVI; H.264, 10-bit H.264, HEVC, VP9, MJPEG; truncated file); `decoder_list_names_codecs_without_hardware_wrappers`, `missing_decoders_are_named`; media `video_format_matrix_renders_poster_frames`, `video_poster_frame_respects_rotation`; integration `the_format_matrix_is_played_from_originals_or_marked_for_conversion`. **New:** hostile files (empty, noise, text, a photo, an HLS playlist and a concat list that name another file, frames above 8192 × 8192) are refused by probe, poster, preview and export; names that look like options or URLs (`-i.mp4`, `concat:a.mp4\|b.mp4`, `pipe:0.mp4`) are read as plain files; ffprobe output that is too large, too deep or out of range is refused (`hostile_probe_output_is_refused`) | Passes. **Hardened while closing:** FFmpeg and ffprobe now open videos only through the `file:` protocol with the MP4/MOV, Matroska/WebM and AVI demuxers (ADR 0046). A unit test (`every_ffmpeg_run_is_limited`) checks the guard and the limits of every argument list |
| Output validated | Every converted preview and export is checked with ffprobe: codec, size, sound, duration (`converted_previews_are_vp9_webm_and_can_be_cancelled`, `video_exports_apply_the_recipe_in_every_available_format` for every format the installed FFmpeg offers, `video_exports_convert_with_the_edit_and_list_failures`). **New:** `lying_tools_are_not_believed`: a fake FFmpeg that reports success after writing garbage, or a valid video of the wrong kind, is refused as "not valid" | Passes |
| Cancel | Process `long_runs_report_lines_and_stop_when_cancelled`; `conversions_queue_cancel_fail_and_retry` (queued and running previews); `video_exports_report_progress_and_keep_nothing_when_cancelled` (nothing kept). **New:** `hanging_tools_are_killed_at_the_limit_or_on_cancel` checks that the cancelled FFmpeg process has really ended | Passes |
| Time limits | Process `timeout_kills_the_child`; `progress_and_time_limits_follow_the_duration`. **New:** a fake FFmpeg that never ends is killed at the poster timeout and at the (shortened) conversion limits of preview and export; the whole export job ends with the video named in its issues and no partial file (`an_export_stuck_in_ffmpeg_is_stopped_and_retried`) | Passes. Conversion limits can be shortened with `RenderTools::max_conversion_time` (ADR 0046) |
| Retry | `conversions_queue_cancel_fail_and_retry` (a time limit is shown but not remembered; content failures are remembered until a retry); E2E 14 "Try again: 1 video" after a failed export. **New:** a timed-out export succeeds when tried again | Passes |
| Resource limits | Pixel limit (`-max_pixels`, 8192 × 8192; **new:** an oversized video is refused before decoding), thread limits, preview size limit (`-fs`), one conversion at a time (`conversions_queue_cancel_fail_and_retry`), one export per library (`video_exports_report_progress_and_keep_nothing_when_cancelled`), bounded tool output (`MAX_OUTPUT_BYTES`, `MAX_LINE_BYTES`; **new:** `crashing_and_flooding_tools_fail_with_a_short_reason` with 64 MiB of error output and a 16 MiB line), cache budget for Motion Photo videos | Passes |

Totals at the gate: Rust 282 tests (L1), web unit tests 86, browser E2E 76 steps (E2).
All are green locally and in CI.

## Scope delivered

| Spec item | Where | ADR |
| --- | --- | --- |
| Format matrix, playback | MP4, MOV, WebM, MKV, AVI; originals played when the browser can, missing decoders named | 0042 |
| Converted previews | WebM (VP9/Opus) in the background with progress, cancel, limits, ffprobe check, retry; viewer fallback | 0042 |
| Video edits | Trim, turn, flip, mute as versioned recipes with undo/redo; editor with live preview | 0043 |
| Export and conversion | MP4 (H.264/AAC), WebM (VP9/Opus), WebM (AV1/Opus) as offered by the installed FFmpeg; size, quality, sound; progress, cancel, retry | 0044 |
| Live Photos, Motion Photos | Pairs by name and length, one medium in listings and the trash; Motion Photos read from the XMP and checked; «Play motion» | 0045 |
| Robustness | Guarded FFmpeg input, hostile files, fake tools | 0046 |

## Found and fixed during M3

- **Day counts of the timeline counted the hidden Live Photo videos.** The triggers
  now leave paired videos out (migration 0026).
- **Pairing ran when an import plan ended**, which kept the folder busy and made an
  immediate copy fail with a conflict on Windows. Pairing now runs only after the
  copy.
- **An unreadable conversion result was reported as a tool error.** It is now named
  an invalid result (step 6).
- **FFmpeg picked its demuxer from the content.** A disguised playlist or photo could
  be read as such by FFmpeg builds that allow it. Inputs are now guarded (ADR 0046).
- **Two timing-dependent tests** (progress read too early, thumbnails counted as
  conversion leftovers) were made exact.

## Deviations and open items (not blocking the gate)

- **macOS/Windows video:** CI runners have no media tools, so the video criteria are
  verified on Linux only. Verified at M7 with bundled tools. The fake-tool tests are
  shell scripts and run on Unix only.
- **Memory per process:** FFmpeg's memory is bounded through the pixel limit,
  threads and one conversion at a time, not by an OS limit (SEC-01.3 stays In
  Progress; sandboxing is planned).
- **Tools that leave children behind:** a tool that forks a process that keeps the
  output pipe open would be stopped only at the time limit. FFmpeg does not do this.
- **Motion Photos in HEIF and Samsung's trailer format** are not recognised yet (ADR
  0045). Apple's content identifier is not read; pairs are found by name and length.
- **Containers beyond MP4/MOV, Matroska/WebM and AVI** (MPEG-TS, MXF, …) are not read
  (ADR 0046); hardware decoding is not used.
- **AV1 export** is offered only where FFmpeg has `libsvtav1`.
- **From earlier milestones, still open:** RAW unverified (licensed samples needed),
  CAT-07 network mounts and the NAS test, installers and bundled media tools (M7).
