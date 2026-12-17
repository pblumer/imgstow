# 0005 Asset identity, content hash and capture time provenance

- Status: Accepted
- Date: 2026-12-17
- Requirements: CAT-01, CAT-02, LIB-02.1, LIB-04.1

## Context

The specification requires stable asset IDs not tied to file names or paths, a content
hash for integrity (not the sole identity), protection against path collisions, and a
capture time with time zone and provenance.

## Decision

- IDs are UUIDv7 (time-ordered, generated locally, no coordination).
- An `Asset` (logical media item) has one or more `AssetLocation`s (physical copies)
  with relative path, size, modification time, SHA-256 and presence. A changed file
  keeps its asset; two files with the same hash remain two assets in M0 (duplicate
  handling is LIB-03, M1).
- `RelativeMediaPath` rejects absolute paths, `..`, NUL and empty components and keeps a
  collision key (Unicode NFC + lowercase) to detect case/normalization collisions.
  Windows reserved names (CON, NUL, COM1 …) are detected by a domain helper for future
  managed writes; existing files are read as they are.
- `CaptureTime` stores the local wall-clock time as recorded, the UTC offset if known,
  a sortable key and the source: EXIF original → EXIF digitized → container (video) →
  file modification time → cataloged time. An unknown offset stays unknown; it is never
  silently assumed to be UTC.
- File times are converted to the local zone offset valid at that instant
  (`jiff` with the system time zone database), not to UTC. `scan::METADATA_VERSION` is
  stored per location; a rescan re-reads metadata of unchanged files written by an
  older version without re-hashing.

## Alternatives considered

- Content hash as asset ID: breaks when a file is edited externally and merges intended
  duplicates.
- Path as identity: breaks on rename/move.
- `time`'s local offset: unavailable/unsound in multi-threaded processes on Unix.

## Consequences

- The sort key is the UTC instant when the offset is known and the local wall-clock
  time otherwise; photos without offset can therefore be off by the zone difference
  relative to photos with one. The UI shows the time as recorded plus the offset.
- Moving a file appears as missing + new until move detection by hash exists (M1).
