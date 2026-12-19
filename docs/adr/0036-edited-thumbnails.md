# 0036 Edited photos in the grid and the viewer

- Status: Accepted
- Date: 2026-12-19
- Requirements: EDIT-01, LIB-02.1, LIB-02.5

## Context

After editing, the grid and the viewer still showed the original. Users expect
the library to show their result, while the editor's before/after needs the
original. Thumbnails are cached by content hash (cache budget of ADR 0025) and
browsers cache them for five minutes.

## Decision

- **Which edit is shown.** The most recently changed variant, when the recipe at
  its head changes the picture (ties broken by variant id). The same rule picks
  the default variant of a photo export (ADR 0035). A photo whose newest variant
  is unedited (for example after undoing every step) is shown unedited.
- **Token.** Every asset summary carries `edit`: `<variant id>-<variant
  revision>` of the shown edit, or nothing. The variant's revision changes with
  every save, undo, redo or rename, so the token follows the edit. It is read in
  the same query as the rest of the summary.
- **Cache.** Edited derivatives are cached next to the originals' as
  `<sha256>-<edge>-e<token>.jpg`; the file name also is the HTTP validator.
  Old files are not deleted when the edit changes: the least-recently-used
  eviction of the cache budget removes them. Edited renders are not recorded as
  derivative records (a failure is retried, not remembered).
- **Rendering.** The engine of ADR 0033 renders a JPEG (quality 85, sRGB) whose
  longer edge after cropping is at most 320 (grid) or 2048 (viewer) pixels. The
  original is decoded larger when the recipe crops or straightens, up to
  4096 pixels, so a crop keeps its sharpness.
- **URLs.** Clients add the token as `?e=<token>` to the thumbnail and preview
  URLs, so a browser loads the new picture right after a change instead of
  using its five-minute copy. `?original=true` returns the unedited picture
  (the editor's before view and its histogram base).

## Consequences

- An edit shows up in the grid, the filmstrip, the viewer and the duplicates
  dialog once the asset event arrives (about 300 ms debounce).
- The first view of an edited photo costs one render (like a first thumbnail);
  thumbnails are not rendered ahead for edits.
- Album covers use the plain URL and may show an old picture for up to five
  minutes after an edit.
