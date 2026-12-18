# 0020 Text search with an FTS5 trigram index

- Status: Accepted
- Date: 2026-12-18
- Requirements: LIB-03.3 (indexed search with combinable filters and stable
  paging), PERF-03 (search p95 < 200 ms on 100k)

## Context

M1 lists "search/filter". Filters (kind, rating, marks, tags, albums, folders,
smart albums) existed; there was no way to find a medium by what a user remembers
of it: part of a file or folder name, a tag, an album, a camera or a lens. File
names such as `IMG_4711.JPG` or `DSC04711` are matched by fragments, not by words,
so a word tokenizer does not fit. Names contain umlauts and accents that users
often type without them.

## Decision

- One search document per asset (`search_docs`) holds format, camera make and
  model, lens, every file path (folder and file names), tag paths and album names.
  An FTS5 index with the `trigram` tokenizer and `remove_diacritics 1` covers it
  (external content, migration 0011). Any substring of three or more characters
  is found, ignoring case and accents ("zurich" finds "Zürich").
- Triggers on assets, locations, asset tags, tags, album items and albums refresh
  the document of the affected assets. A refresh writes only when the text
  differs. The view `search_text` defines the text in one place.
- A search is up to 8 whitespace-separated terms (200 characters, no control
  characters; `SearchTerms` in the domain crate). Every term must match. Terms are
  bound as quoted FTS5 phrases, so operators like `OR`, `NEAR` or `*` are literal
  text. Terms of one or two characters cannot use trigrams and are matched by
  substring over the documents the other terms selected.
- The search is a filter like the others (`q` on the timeline endpoints): it
  combines with every view and filter and keeps keyset paging and the timeline
  summary.
- The set of matches is built once; the query uses `+a.id IN (…)`, so SQLite
  walks the timeline index in order and stops after a page even when a term
  matches most of the library. Without it SQLite looped over the matches by
  primary key and sorted them (300 ms at 100k for a term that matches
  everything); a correlated `EXISTS` re-evaluated the FTS query per row (14 s).
- The web UI has a search field in the view header (debounced 250 ms, Enter
  applies at once, Esc clears; "Clear filters" clears it too).

## Consequences

- Measurements: see `docs/planning/poc-results.md` (synthetic catalog at 100k and
  1M, and a real-file catalog at 100k).
- The index costs storage (roughly the size of the text times the trigram
  overhead) and write time per new asset: about 0.3 ms per file on the reference
  machine (first scan of 20k small JPEGs 12.8 s without and 18.3 s with the
  index). For real photos, hashing several megabytes per file dominates, so the
  share is a few percent. FTS5 itself costs about 30 µs per document; the rest is
  the trigger and the document upsert inside the location insert. Assets get no
  trigger of their own on insert: they are always inserted with their first
  location in one transaction, and a second trigger would write every document
  twice.
- Not covered: EXIF/IPTC descriptions and keywords inside files (LIB-04.1, IPTC/XMP
  reading is planned), search in the trash view text, fuzzy matching and ranking
  by relevance (results stay in timeline order), and two-character terms beyond
  ASCII case folding.
