# 0023 Manual album order and covers

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-03.1, LIB-02.4, CAT-06, LIB-04.4

## Context

ADR 0013 left two parts of LIB-03.1 open: a manual order of the media in an album and
a cover image. An album view so far was the timeline with `album=<id>`, ordered by
capture time and grouped by day, month or year. A manual order has no dates to group
by, and it has to keep the properties the timeline already has: pages of up to 500
media, random access for a virtualized grid (ADR 0011) and no silent overwrite when two
windows change the same album (CAT-06).

## Decision

- **Position per membership**: `album_items.position` (ascending, from 1) with an index
  `(album_id, position, asset_id)`. New media are appended. The migration numbers the
  existing media in the order they were added (`added_at`, then id).
- **A third timeline order `manual`**, valid only together with `album`. Pages join the
  album's items first and follow the position index; the keyset cursor is
  `m|<position>|<id>`. The timeline summary has a single group with the day `""` and
  the album's count; random access is `day=""` plus `offset`. All filters still apply.
  The client offers "Album order" only in albums, shows no sections there and keeps the
  choice per browser (`albumOrder`) apart from the date order elsewhere.
- **Moving media**: `POST /albums/{id}/order` with the album revision, the media to move
  (in the order they should take) and the medium to put them before, or none for the
  end. Media that are not in the album are skipped; a target that is not in the album or
  is moved itself is refused. Positions are written densely again, only for rows that
  change, in one transaction; the revision rises. Unlike adding and removing (which
  commute), a move depends on the order seen, so a stale revision is `409` and the
  client reloads the album list.
- **Cover**: `albums.cover_asset_id`, set with `PATCH /albums/{id}` (`cover_id`, with
  the revision). It must be a medium of the album. The album reports `cover_id` (the
  chosen medium while it is in the album and not in the trash, otherwise the first one in
  album order) and `cover_chosen`. Removing the medium from the album or from the catalog
  forgets the choice; the trash only hides it until it is restored. Not a foreign key,
  so purging needs no cascade beyond one `UPDATE`.
- **Export and roundtrip**: `albums.json` lists for every album the exported media in
  album order (`order`) and the chosen cover (`cover_id`); both fields are optional, so
  older exports stay valid. Applying an export appends new members in the export's order
  and chooses the cover for new albums, for existing albums without a chosen cover, and
  with "export wins" whenever it differs. The order of media already in an album is kept
  (only-add semantics of ADR 0022).
- **Client**: drag and drop of the selection onto a tile (before it) or below the last
  row (to the end), plus "Move to the beginning" / "Move to the end" buttons for the
  keyboard. "Use as album cover" in the details panel; the sidebar shows the cover as a
  small thumbnail.

## Alternatives considered

- *Fractional or gapped positions*: fewer rows written per move, but they need
  renumbering eventually and make the cursor less simple. Moving 100 of 5000 media takes
  about 80 ms with dense positions, so this is not needed now.
- *Order as a JSON array on the album*: one row per change, but no index for pages and
  every add or remove would rewrite the whole list.
- *Manual order without random access* (cursor only): simpler, but the grid jumps to any
  position by scroll height; one group with an offset keeps that.

## Consequences

- Measured (i7-13700H, synthetic catalog with 100'000 media, album of 5000, p95): manual
  order days 20 ms, first page with total 30 ms, a page at offset 4500 35 ms, moving
  100 media to the front 82 ms; capture order in the same album 55 ms for the first page.
- Adding 5000 media to an album takes about 1 s (1.5 s before this change on the same
  machine; ADR 0013's 0.14 s was measured before the search index of ADR 0020).
- The export format gains two optional fields; format version stays 1.
