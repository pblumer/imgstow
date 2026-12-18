# 0019 Browser end-to-end tests with Playwright, and decode limits

- Status: Accepted
- Date: 2026-12-18
- Requirements: QA-04 (web E2E with reproducible media), SEC-01.3 (limits for
  untrusted media), threat model T-16

## Context

Until now the web interface was checked by ad-hoc scripts that drove a headless
Chromium over the DevTools protocol from the session scratchpad. They found real bugs
but were not repeatable, not in the repository and not in CI. The specification asks
for web and desktop E2E tests with reproducible media covering, among others, first
start, an external folder, import, search, album, rating, export, trash and restore,
rights, offline providers and migration.

Decoding untrusted media already ran in subprocesses with timeouts. There was no
limit on dimensions or file size: a small PNG that declares 60 000 × 60 000 pixels
would make libvips allocate gigabytes. libvips also has loaders it marks as
"untrusted" (ImageMagick, SVG, JPEG 2000, PPM, CSV, …) that it uses by content
sniffing, whatever the file name says.

## Decision

**E2E.** `tests/e2e` is a separate npm package with `@playwright/test` (pinned) and
Playwright's Chromium. The user chose Playwright over keeping hand-written CDP scripts
for its waiting model, traces and maintenance. Each spec file starts its own
`imgstow-server` (debug build with the embedded UI) on a random loopback port with a
fresh data folder, a copy of `tests/fixtures/media` in a fixed layout and a new
access key taken from the sign-in link the server prints. Spec files run in parallel;
the steps inside one file run in order on one page. Every spec that touches media
compares SHA-256 and modification time of every original before and after. The tests
use the English UI texts and accessible roles and names, not CSS classes, wherever
the UI provides them. CI runs the suite in its own job on Ubuntu 24.04, which
Playwright supports, with libvips and FFmpeg installed.

**Decode limits.** Before an image is decoded for a preview, its size is read from
the header alone (in-process where the `imagesize` crate knows the format, otherwise
`vipsheader`). Images above 250 megapixels or 2 GiB are refused as unsupported
content and remembered like any other content failure (retried after a tool upgrade).
FFmpeg gets `-max_pixels` (8192 × 8192). Every libvips subprocess runs with
`VIPS_CONCURRENCY=2`, and for all non-RAW formats with `VIPS_BLOCK_UNTRUSTED=1`, so a
file whose content only an untrusted loader can read is not decoded. RAW files are
the exception: libvips marks its only RAW loader (LibRaw) as untrusted too, and
blocking it would remove RAW previews.

## Consequences

- The suite covers first start, the referenced folder and its tree, details,
  rating, favourite, tags, filters, albums, smart albums, trash and restore,
  duplicates, import from a memory card, export with checksum verification, sign-in
  and wrong keys, the media-root allow-list and a folder that goes offline and comes
  back. It found two client bugs on its first runs (a job's final state overwritten
  by the late response that started it, which left a scan or an import shown as
  running forever) that are fixed with unit tests.
- Not covered yet: desktop (Tauri) E2E, which needs a WebKitGTK/WebView2 driver;
  migration of an older catalog through the UI (covered by Rust tests); S3 and other
  remote providers (M4); non-destructive edits (M2).
- A legitimate image above 250 megapixels gets no preview; the limit is a constant in
  `crates/metadata/src/limits.rs` and part of the renderer's configuration.
- Memory of a decoder process is not capped by the operating system yet (that needs
  platform-specific code: rlimits, job objects); the pixel limit bounds what a decoder
  is asked to produce, and the timeout bounds its time.
- RAW decoding through LibRaw remains a residual risk (T-16); it runs in a subprocess
  with a timeout.
