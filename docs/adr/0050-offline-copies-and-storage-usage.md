# 0050 Offline copies, storage filter and measured usage

- Status: Accepted
- Date: 2026-12-20
- Requirements: STO-03 (offline cache, pins, storage filter, measured
  usage), LIB-02 (timeline filters)
- Builds on: ADR 0030 (staged copies), ADR 0047, 0048 (S3), ADR 0049
  (transfers)

## Context

The specification asks for:
- one library view with a storage filter;
- offline pins for albums and media;
- LRU or budget-based caching;
- requests and bytes that are measured, not estimated.

Write and import jobs must not delete offline pins as if they were ordinary
cache entries. Shared changes while offline are out of scope until
synchronisation is reliable.

imgstow already keeps a bounded least-recently-used cache of downloaded
S3 originals (ADR 0047) and a thumbnail cache with a budget. Both may lose
any entry at any time, so neither can promise that a medium stays viewable
on a train.

## Decision

- **Pins and an offline store.**
  - Media and albums can be pinned. A pinned album covers every medium in
    it, including media added later, and the video of a pinned Live Photo
    comes along.
  - The originals of pinned media are copied into an *offline store*
    (`<data>/offline`, next to the cache, not inside it). Files are keyed by
    their SHA-256, so content kept by several media or libraries is stored
    once.
  - The store is not a cache: no budget or LRU trimming touches it. A copy
    goes only when no library wants it any more, at the next sync.
- **Copies like every other copy.**
  - The store is used as a transient managed folder: copies are staged,
    checked against the cataloged SHA-256, then placed without replacing
    anything (ADR 0030).
  - A copy that does not match the catalog is refused and named in the job.
  - Rows are recorded only after the file is in place. Stray files from an
    interrupted sync are removed at the next one.
- **No copy where none is needed.** A medium that already has a present
  copy in a folder on the same disk as the store is counted as *on this
  disk* and gets no offline copy. The disk is compared by device id on Unix;
  elsewhere every pinned medium is copied.
- **Sync as a job.**
  - The `offline_sync` job runs at startup for libraries with pins, after
    every pin change, when media are added to a pinned album, and on
    «Sync now».
  - One sync runs at a time; further requests queue up per library.
  - Media whose storage is unreachable wait and are retried at the next
    sync.
  - Before each copy the free space must exceed its size plus a 512 MB
    reserve; otherwise the sync stops with a clear message.
- **Reads fall back to the offline copy.**
  - Every read of an original goes through one function: viewer,
    thumbnails, previews, edits, video previews and playback, exports,
    similar-photo hashing.
  - It takes a reachable copy on storage first. Without one, or when the
    storage fails as unavailable, it uses the offline copy.
  - In the catalog, a medium with an offline copy counts as *available*, and
    the smart-album rule «online» includes it.
- **Storage filter.** The timeline filters by where media are:
  - in folders: a present copy on a filesystem root;
  - in buckets: a present copy in object storage;
  - kept offline: an offline copy exists;
  - not reachable now: no readable copy and no offline copy.
- **Measured usage.**
  - The S3 provider counts requests, bytes downloaded and bytes uploaded per
    root (bucket and prefix), from the actual responses.
  - The settings show these figures since the start, next to the state of
    the offline store: pinned, stored, already on this disk, waiting, not
    reachable, free space.
- **Read-only while offline.** Offline copies are for viewing and exporting.
  Marks and edits stay in the local catalog as before; nothing is synced to
  other devices (no shared offline writes).

## Alternatives considered

- *Exempting pinned entries from the LRU cache.* That would mix two promises
  in one folder, and the cache is per provider (S3 only). Drives and NAS
  folders need offline copies too.
- *Pinning per file path.* Paths change with moves and transfers. Content
  addressing survives them and needs no update when a medium gains a copy.
- *Persisted usage counters.* Useful for monthly cost estimates, but they
  need a retention policy. For now the figures cover the running process and
  say so.

## Consequences

- The offline store holds full originals in the data folder, unencrypted,
  with the same protection as the catalog and the caches (threat T-34).
  Unpinning removes them at the next sync.
- Media that are only in the offline store can be viewed and exported. They
  cannot be transferred, because transfers read from storage.
- Open:
  - a grid symbol for media kept offline (the details panel and the filter
    show it for now);
  - counters kept across restarts;
  - detecting the same disk on Windows and macOS without Unix device ids.
