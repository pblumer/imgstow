# 0034 Edit variants and revisions

- Status: Accepted
- Date: 2026-12-19
- Requirements: EDIT-01, CAT-06, LIB-03.2

## Context

The specification asks for versioned recipes, reset, undo/redo, several edit
variants per photo, optimistic concurrency for edit revisions and a smart album
criterion "edited". Undo must survive a restart ("recipe restart" in the M2 gate).

## Decision

- A photo has up to 20 named **variants** (`edit_variants`); names are unique per
  asset, case-insensitively. Each variant keeps numbered **revisions**
  (`edit_revisions`, the recipe as JSON) and a `head`: the revision in effect,
  0 meaning unedited.
- **Save** writes revision `head + 1` and drops the revisions above the old head
  (the redo branch), like any editor. **Undo/redo** only move `head`, so they are
  cheap and persistent. **Reset** is saving the neutral recipe, hence undoable.
- At most 200 revisions per variant: older ones are dropped on save. Undo then
  stops at the oldest revision kept rather than jumping to the original.
- Every change carries the variant's `revision` token; a stale token answers 409
  (CAT-06), nothing is overwritten silently.
- `edited` is stored per variant (recipe at `head` is not the identity) and per
  revision, so the smart album criterion `edited` is an indexed sub-query.
- Purging an asset from the catalog removes its variants and revisions; moving
  it to the trash keeps them.
- API: `GET/POST /assets/{id}/edits`, `PUT /edits/{id}/recipe`,
  `POST /edits/{id}/steps` (`undo`/`redo`), `PATCH`/`DELETE /edits/{id}`,
  `GET /edits/{id}/history`. Changes publish an `assets` event.

## Alternatives considered

- Undo in the browser only: lost on reload, not shared between devices.
- One recipe per asset with an append-only log: no variants, and undo would have
  to replay the log.
- Storing diffs between recipes: recipes are a few hundred bytes; full copies are
  simpler and robust against format changes.

## Consequences

- Rendered output of variants (thumbnails and previews of the edited picture,
  the "RenderedVariant" of the specification) follows with the editor UI and
  export; the grid still shows the original.
- The metadata export does not contain recipes yet (LIB-04.4 follow-up).

## Update (2026-12-22)

Exports hold the recipe in effect of every edited variant, and applying or
importing an export creates them again (`docs/formats/export-v1.md`). The M7
exit scenario found the gap: edits would have been lost when leaving imgstow
or moving to another installation. The history stays in the catalog.
