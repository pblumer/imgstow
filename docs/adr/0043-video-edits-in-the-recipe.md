# 0043 Video edits as part of the edit recipe

- Status: Accepted
- Date: 2026-12-20
- Requirements: VID-01.2 (trim start and end, turn and flip), CAT-06 (edits
  versioned, undo/redo, restart), EDIT-01 (non-destructive)

## Context

Photos are edited through recipes with variants and revisions (ADR 0033,
0034). Videos need trimming, turning, flipping and removing the sound; the
specification rules out a full video editor or a timeline in the beta. The
original must never change, and an edit must survive restarts with undo and
redo like a photo's.

## Decision

- **One recipe format.** `EditRecipe` gets a `video` part: `trim_start_ms`,
  `trim_end_ms` (absent: to the end) and `mute`. It is left out of the JSON
  when neutral, so photo recipes stay byte-identical. The recipe version stays
  1: older recipes read as before.
- **Kind rules where the medium is known.** The domain checks the values
  (a clip is at least 100 ms). The application checks the medium: a video
  takes only the video part, quarter turns and flips (no light, colour,
  detail, straightening or crop); the clip lies within the probed duration; a
  photo takes no video part. Both apply to new variants and saved revisions.
- **Same variants and revisions.** Videos use the variant and revision store
  of photos unchanged: undo, redo, restart, the "edited" smart album
  criterion and the conflict token come for free.
- **Posters show the edit.** The grid's edited poster is taken from the clip's
  start (`-ss`), with the turns and flips applied by FFmpeg filters
  (`transpose`, `hflip`, `vflip`) after the display rotation, in the order of
  the photo pipeline (turn, then flip).
- **Players show the edit in the browser.** The viewer and the editor play the
  original (or its converted preview) and show the edit live: a CSS transform
  for turns and flips, the clip's start and end enforced on every frame while
  playing, the sound muted. Nothing is rendered on the server until an export
  (M3 step 4).
- **Editor.** A separate `VideoEditor` (same layout as the photo editor):
  start and end sliders, «Start here» and «End here» (keys I and O) at the
  player's position, «Play clip», turn and flip, «Remove the sound»,
  before/after, reset, undo/redo.

## Alternatives considered

- **A separate video recipe and store.** Duplicates versioning, conflicts and
  restart handling for three fields.
- **Rendering a trimmed preview on every change.** Slow for long videos and
  pointless while the browser can show the same result.
- **Frame-exact trimming in the editor.** Browsers seek to times, not frames;
  the export cuts by time with re-encoding, which is exact to a frame.

## Consequences

- An edited video looks edited in the grid, viewer and editor without a
  conversion.
- Presets stay photo-only (they carry no video part; ADR 0037 skips videos).
