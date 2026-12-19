# 0041 Property tests for parsers of untrusted input

- Status: Accepted
- Date: 2026-12-19
- Requirements: QA-06 (fuzzing of untrusted parsers and path handling)

## Context

imgstow reads input it does not control:

- the EXIF, XMP and IPTC-IIM blocks of photos;
- sidecars that other programs wrote;
- the output of `vipsheader` and `ffprobe`;
- relative paths from the file system;
- search text, tags and scan filter patterns from the user;
- the area and the custom tile URL of the map.

A panic or an endless loop in any of them stops a scan or a request. A wrong
acceptance can do more harm: a path that escapes its root, a sidecar that
changes on every write, or a tile URL that widens the page's security policy.

Two tools were considered:

- `cargo-fuzz` (libFuzzer) finds deeper bugs over long runs. It needs the
  nightly toolchain, its own targets and a corpus, and it does not run in the
  normal test suite.
- `proptest` generates input from strategies, shrinks a failure to a minimal
  case and stores it for later runs. It works on the pinned stable toolchain and
  runs with `cargo test`, so on every CI run and on all three platforms.

## Decision

- **`proptest` 1.12.0** (MIT OR Apache-2.0) is a dev-dependency of `domain`,
  `metadata` and `application`. Its default features are off (no forking, no
  timeouts), and it is never linked into a binary. The owner approved it on
  2026-12-19.
- **Properties, not only "no panic":**
  - `crates/metadata/tests/properties.rs`:
    - XMP, IPTC-IIM and the sidecar merge on arbitrary bytes;
    - real fixtures (JPEG, PNG, WebP, TIFF, AVIF, sidecar) with overwritten
      bytes and cut short, through the EXIF reader and the block extraction;
    - tool output;
    - ISO 6709 positions in range;
    - sidecar merges that are idempotent, keep foreign content and carry
      exactly the marks.
  - `crates/domain/tests/properties.rs`:
    - accepted relative paths stay below their root and round-trip through
      serde;
    - tags and album names are stable under re-validation;
    - search text becomes quoted FTS5 phrases only;
    - glob patterns keep their documented rules and finish in bounded time.
  - `crates/application/src/map.rs`:
    - an accepted custom tile URL yields exactly one plain `https://` origin
      (2048 cases, a tenth of them accepted);
    - map areas stay in range and round-trip through the six decimals the web
      app sends.
- **Regressions are kept.** Failures are stored as seeds in
  `*.proptest-regressions` next to the tests, are committed, and run first
  every time.
- **`exif::read_from`** reads EXIF from any `BufRead + Seek`, so a damaged file
  can be tested without writing it to disk. `read_file` uses it.

## Consequences

- The first run found a real bug. A tag with `|` in a level (allowed in
  imgstow) was written into Lightroom's `lr:hierarchicalSubject`, where `|`
  separates levels. It read back as another tag, so the sidecar changed on
  every merge. Such tags now stay in `dc:subject` (last level) and
  `imgstow:Tags` only. There is a unit test for it.
- The suite adds about one second to `cargo test`.
- Open: coverage-guided fuzzing with `cargo-fuzz` for the XMP and IPTC parsers
  over long runs, once a nightly toolchain is acceptable. The parsers of the
  photo editor (M2) get the same treatment when they exist.
