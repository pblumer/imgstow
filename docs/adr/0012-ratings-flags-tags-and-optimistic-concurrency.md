# 0012 Ratings, flags, tags and optimistic batch changes

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-03.2, LIB-03.4, CAT-06, API-02

## Context

M1 needs stars, favourites, picks/rejects and hierarchical tags, changed for one
medium or for a large selection at once. Several windows (browser tabs, the desktop
app and a browser) can work on the same library; a change made in one must not be
overwritten silently by a stale view in another (CAT-06). The originals stay read-only:
these marks live in the catalog only (writing them to XMP sidecars is LIB-04.2).

## Decision

- **Fields on the asset**: `rating` (0 = none, 1..5), `favorite`, `flag`
  (`none`/`pick`/`reject`). They are library-wide, not per user: personal ratings
  arrive with multi-user (M3) as a separate table, keeping these as the shared values.
- **Tags** are paths of segments (`Travel/Italy/Rome`), NFC-normalized, segments
  trimmed, at most 10 levels, 100 characters per segment and 300 in all, no control
  characters and no empty segments. A tag is unique per library by its lowercase key;
  the first spelling wins. Tags are created on first use and deleted with their last
  use; there is no separate tag management yet. Filtering by a tag includes the tags
  below it (`key = k OR key >= 'k/' AND key < 'k0'`, an index range, not `LIKE`).
- **One endpoint for every change**: `POST /libraries/{id}/assets/changes` with
  `items: [{id, revision}]` (1 to 5000, no duplicates) and any of `rating`, `favorite`,
  `flag`, `add_tags`, `remove_tags` (at most 50, none both added and removed). The
  whole batch runs in one transaction. Every item is a compare-and-set on
  `assets.revision`: matching items are changed and their revision is incremented;
  items with another revision are returned as `conflicts` with their current revision
  and stay unchanged; unknown items are `missing`. The response lists all three.
- **Visible conflicts**: the web client keeps the revision it saw for every selected
  medium. On conflicts it shows how many media were changed elsewhere and what would
  be applied; "Apply anyway" repeats the change with the current revisions the server
  returned. Nothing is overwritten without that explicit step.
- **Large changes are confirmed**: above 20 media the client shows the count and the
  effect before sending (LIB-03.4 preview). A batch is not a durable job: it is one
  short transaction (about 0.3 s for 5000 media), so it either happens completely or
  not at all; per-item errors are conflicts and missing items.
- **Other windows learn about changes** through a new server-sent event `assets`
  (`{"ids": [...]}`) on the library event stream (ADR 0011's SSE). Clients reload
  visible pages, tags and the details panel, debounced. Every change is recorded in
  the audit log (`assets.update`, count and fields, no file names).
- **Filters**: the timeline (`/timeline` and `/assets`) accepts `min_rating`,
  `favorite`, `flag` and `tag`, combinable with folder and kind. Day counts for such
  filters are computed live (the `asset_day_counts` table only serves the unfiltered
  and folder-free views).

## Alternatives considered

- *Last write wins*: simplest, but loses changes from a second window without anyone
  noticing; CAT-06 rules it out.
- *A lock per selection*: needs lease handling and blocks other windows for long
  edits; revisions detect the rare conflict instead.
- *Batch changes as background jobs*: needed for file operations (move, convert), not
  for catalog fields; a single transaction is faster and cannot leave half a batch.
- *Tags as free text on the asset*: no hierarchy, no rename later, no counts.

## Consequences

- Measured (i7-13700H, synthetic catalog, p95): at 100'000 media the rating,
  favourite and tag filters stay below 45 ms for days and first page; at 1'000'000
  they need 170-260 ms because rating/favourite are not indexed. Indexed search with
  combinable filters (LIB-03.3) has to add suitable indexes or a search index.
- Smart albums (LIB-03.2, second part) and albums (LIB-03.1) build on these fields and
  the same revision rules.
- The selection is capped at 5000 media per change, matching the server limit.
