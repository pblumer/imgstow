# 0003 Native media tools as isolated subprocesses

- Status: Accepted
- Date: 2026-12-17
- Requirements: MED-01.1, MED-01.2, VID-01.3, SEC-01.3, ARC-06

## Context

Thumbnails, dimensions and video metadata need libvips, LibRaw and FFmpeg. Media files
are untrusted input; decoders are large C/C++ code bases with a history of memory-safety
bugs. A crash or hang in a decoder must not take down the catalog or the UI.

## Decision

Use the command-line tools of these libraries through a small, shared subprocess runner
(`crates/metadata/src/process.rs`) instead of in-process FFI:

- `vipsthumbnail` (photos; RAW through libvips' LibRaw loader), `vipsheader -a`
  (dimensions, orientation), `ffprobe` (JSON) and `ffmpeg` (video posters).
- Argument lists only, never a shell; input as `file:<absolute path>` for FFmpeg; null
  stdin; wall-clock timeout; kill on drop; bounded and drained stdout/stderr.
- File names containing `[` are passed through a neutral symlink, because libvips parses
  `name[options]`.
- EXIF is parsed in process with the pure-Rust `kamadak-exif` crate (memory safe).
- Tool discovery: an optional bundled tools directory first, then `PATH`. The tool
  version is part of the derivative generator string, so failed derivatives are retried
  after an upgrade.
- Error contract: missing tool or timeout → `Unavailable` (not remembered); a failing
  run → `Unsupported` (remembered per generator, no retry storm).

## Alternatives considered

- FFI bindings (`libvips` crate, `ffmpeg-next`, LibRaw C API): faster per call and no
  process start, but a decoder crash kills the process and FFI lifetimes need careful
  unsafe code. Can be revisited for the editor preview pipeline (M2), where latency
  matters more, behind the same port.
- Pure-Rust decoders (`image`): no HEIC/RAW/video coverage.

## Consequences

- Process start costs a few milliseconds per file; acceptable for scanning and
  thumbnails (bounded concurrency).
- Packaging must ship or require the tools; which builds may be redistributed is open
  (see the license inventory: the Arch FFmpeg build is GPL-3.0).
- RAW support through libvips' `dcrawload` is implemented but not verified (no licensed
  RAW sample yet); no RAW support is claimed. *Update 2026-12-24: tested, see ADR 0076.*
