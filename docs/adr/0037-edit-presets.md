# 0037 Edit presets

- Status: Accepted
- Date: 2026-12-19
- Requirements: EDIT-01, CAT-06

## Context

The spec asks for presets that can be saved, imported and exported, and applied
to many photos without changing any original. A recipe (ADR 0034) mixes the look
of a picture (light, colour, curves, detail) with its geometry (rotation, flips,
straightening, crop), which only makes sense for that one picture.

## Decision

- **Content.** A preset is a name and a recipe whose geometry is always neutral.
  Saving a preset drops the geometry of the recipe it was made from.
- **Applying.** The photo keeps its geometry; everything else is replaced by the
  preset's look (not added to it), so applying twice gives the same result.
  In the editor the result is a normal revision. For a selection, a job
  (`apply_preset`) saves a new revision of each photo's shown variant (the rule of
  ADR 0036) or creates a variant for photos that have none; photos that already
  have the look are counted as unchanged. Videos and media of other libraries
  are skipped with a note. The look is read once when the job starts. A photo
  that is changed elsewhere at the same moment is retried, then skipped with a
  note. Every photo can be undone on its own; originals are never touched.
- **Scope.** Presets belong to the catalog, not to a library (at most 500, names
  unique regardless of case, 1 to 80 characters). Each preset has a revision
  token (CAT-06) for rename, change and delete. Deleting a preset leaves photos
  it was applied to as they are.
- **File format.** JSON: `{"format": "imgstow.edit-preset", "version": 1,
  "name": …, "recipe": …}`, unknown fields refused. Import refuses other
  formats, newer file or recipe versions and invalid values, and gives a taken
  name a number (`Mono 2`). Export downloads `<name>.imgstow-preset.json`.

## Consequences

- A preset can be shared between catalogs and people without carrying a crop
  that belongs to another picture.
- A preset is a snapshot: changing it later does not change photos it was
  applied to (they keep their own recipes and history).
- Presets that only adjust some sliders are not possible yet: a preset always
  sets the whole look. Partial presets can be added with a new file version.
