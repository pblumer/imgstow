# 0014 Smart albums as parameterized rules

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-03.2, CAT-06, API-02, PERF-03

## Context

LIB-03.2 asks for smart albums with combined rules over date, camera, lens, file format,
capture location, rating, tags, edited state, online/offline and import source, with
the explicit constraint that rules are parameterized and never run as free SQL. A smart
album has to stay current without maintenance: a medium that gets four stars appears
in "4 stars and more" without further action. The same rule engine should serve the
live preview while a rule is being edited.

## Decision

- **A rule is a typed record, not a query language.** `SmartRule` has a fixed set of
  optional criteria: media kind, file formats (any of), capture period (first and last
  local day, inclusive), camera models and lens models (any of), with or without
  capture location, minimum stars, favourites only, pick/reject/none, tags (all of,
  each including the tags below it), available or offline, and storage roots (any of).
  Set criteria combine with AND. There is no OR between criteria and no nesting; this
  covers the common "and" cases and keeps the editor and the validation simple.
- **Validation in the application layer.** The service normalizes a rule before it is
  stored or used. It trims values, removes duplicates and spells tags canonically. It
  also checks the dates as real calendar days (`from <= to`), stars as 1 to 5, at most
  50 values per list with 1 to 200 characters each, and storage roots of the same
  library. An empty rule is refused (it would equal "All media"). Unknown fields are
  rejected (`deny_unknown_fields`), so a client cannot smuggle criteria in.
- **Bound SQL only.** The catalog adapter appends fixed SQL fragments per criterion
  and binds every value (`push_rule`). Camera and lens values are compared exactly;
  they are offered from the library's own values (`GET /libraries/{id}/facets`,
  cameras with their make, lenses and formats, most frequent first). A tag that can no
  longer be read narrows the result to nothing instead of widening it.
- **Stored as JSON** in `smart_albums.rule` (`json_valid` check), next to a name that is
  unique per library case-insensitively, and a `revision`. New optional criteria can
  be added later without a migration of stored rules. Renames, rule changes and
  deletion go through compare-and-set on the revision (`409` when stale, CAT-06), as
  for albums (ADR 0013).
- **Views are timelines.** `smart_album=<id>` resolves the stored rule and joins the
  other timeline filters with AND. So the header filters narrow a smart album further,
  and sections, sorting, random access and multi-select work unchanged. Smart albums
  have their own sidebar section and no folders. `POST
  /libraries/{id}/smart-albums/preview` counts the matches of an unsaved rule. The
  web editor shows that count live (debounced) and refuses empty rules and inverted
  periods before saving.
- **Availability** is decided per copy: a medium is available when it has a present
  copy on a storage root that is not offline. Only media with an unavailable copy
  (missing, or on an offline root) need the per-medium check. They are found through a
  partial index on missing copies and the root index, so "available" and "offline"
  cost little while all drives are connected.
- **Indexes** for the new criteria and value lists: camera (with make), lens and
  format per library, missing copies, and present copies per storage root.
- **Not yet covered**: "edited" needs edit recipes (M2), and "import source" needs the
  managed import with import records (M1 item 6). Both will become further optional
  criteria. Storage roots stand in for the source of referenced folders until then.
- **Update 2026-12-19 — import source**: `import_sources` lists source folders of
  managed imports (as each import recorded its canonical path); a medium matches when
  an import from one of them copied it (committed journal entry), not when it was
  skipped there as a duplicate. The facets list every source with the media it
  brought that are still outside the trash, most recent import first. Paths are
  compared exactly: a card mounted under another path is another source. The field is
  left out of a rule when empty, so stored rules and exports stay as they were.
  Referenced folders keep using `storage_roots`.
  A smart album has no stored count; the view counts live.

## Alternatives considered

- *A small expression language (AND/OR/NOT trees)*: more powerful, but harder to
  validate, explain and edit, and every new operator widens the attack surface. The
  typed record can grow into groups later if real use asks for OR.
- *Saving the URL query of the timeline*: simple, but ties stored data to the HTTP
  surface and cannot express criteria the header has no control for.
- *Materialized membership (like album items)*: instant counts, but every change of a
  rating, tag, scan or drive state would have to re-evaluate every rule.

## Consequences

- Rule queries are counted live; at 100k every criterion stays below the 200 ms target.
  At 1M, criteria that match a large part of the library take longer, like recursive
  folder views (measurements in `poc-results.md`). A search index (LIB-03.3) or
  maintained counts can follow when needed.
- Clients must send only the criteria they set (lists may be empty or absent, never
  `null`).
- The `albums` event also covers smart albums; open smart album views reload on
  `assets` events as every timeline does, so they follow rating and tag changes.
