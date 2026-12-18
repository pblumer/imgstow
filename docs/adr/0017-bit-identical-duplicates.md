# 0017 Bit-identical duplicates by content hash

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-03.5 (first part), LIB-03.6, CAT-06

## Context

LIB-03.5 asks for duplicate detection. Bit-identical content is found by hash. Similar
photos are found separately, by a classic perceptual hash. Nothing is ever deleted
automatically, and similarity is never proof of identity. Candidates are compared by
resolution, date and locations, and the user decides. Every scanned or imported file
already has a SHA-256 (`asset_locations.content_sha256`, indexed). The scan creates
one medium per file, so copies in other folders become separate media with the same
content.

## Decision

- **Groups are computed, not stored.** A group is the set of media of a library,
  outside the trash, with a location of the same SHA-256. The query takes hashes that
  occur more than once in the hash index and narrows them to the library. The result
  is never stale after scans, imports, trash or restore, and no maintenance is needed.
  At 500'000 media with about 10'000 groups, the summary and a page each take about
  120 ms (covering index scan).
- **Only the decision "intended" is stored.** `duplicate_ignores (library_id,
  sha256)` marks a group whose copies are wanted (for example, the same photo in two
  albums' export folders). It no longer counts and moves to its own tab. The mark
  follows the content: a later third copy joins the ignored group.
- **Comparison.** Each group lists its media with thumbnail, location (root and path;
  "file missing" versus "folder offline"), capture time, dimensions, managed folder,
  rating, favourite, tags and albums. Groups are ordered by file size, largest first,
  and paged with a cursor `(size, sha256)`.
- **Suggestion, not action.** The suggested medium to keep is, in order:
  1. one that is available;
  2. the one with the most organisation (rating, favourite, tags, albums);
  3. one in a managed folder;
  4. the one cataloged first. Ids are UUIDv7, so the first one found is most likely
     the original.

  The user can choose any other medium.
- **Decision = keep one, trash the others.** `resolve` checks in one catalog
  transaction that every named medium still belongs to the group and is outside the
  trash. It then optionally merges the organisation of the others into the kept one:
  the highest rating, the favourite mark, the union of tags and the union of albums.
  Finally it moves the others to the trash (ADR 0015), so the decision can be undone
  with Restore and files are never touched. A group that changed in between (a member
  already trashed, a new scan) is reported as *stale*, left unchanged and shown again.
- **Bounded requests.** A request carries at most 100 decisions and 5000 media, and
  each group shows at most 50 media.

## Alternatives considered

- *Materialized group table maintained on every write*: faster to read, but it must
  follow scans, imports, trash, restore and purge. The computed query is fast enough
  and cannot drift.
- *Merging duplicates into one medium with several locations*: keeps every path, but
  changes the medium identity that albums, revisions and the API rely on. It would
  also hide a real second copy on disk. It may come later as an explicit "combine"
  action.
- *Deleting the extra files*: not allowed for referenced folders (read-only, ADR 0004).
  Managed storage would need its own journal steps (ADR 0016). Out of scope; the
  catalog-level trash is enough to clean up the library.
- *Grouping by size, name or date*: cheaper, but not proof of identity. The hash is
  already there.

## Consequences

- A file that was moved shows up as a group of its old, missing entry and the new
  one. The suggestion keeps the available one, so the group also cleans up stale
  entries.
- Similar (not identical) photos by perceptual hash, an optional blur metric and the
  "combine into one medium" action remain open for M2.
