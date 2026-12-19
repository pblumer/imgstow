# 0033 Edit render engine

- Status: Accepted
- Date: 2026-12-19
- Requirements: EDIT-01, SEC-01.3, MED-01

## Context

The editor needs a deterministic pipeline that renders a fast low-resolution
preview and a full-resolution export with the same visible result (M2 gate:
"preview/render golden tests"). Untrusted files must still be decoded out of
process (ADR 0003, ADR 0019). No dependency should be added without need
(ADR 0009).

## Decision

- **Recipe:** `imgstow_domain::edit::EditRecipe`, JSON, `version: 1`, unknown
  fields refused, every value range-checked (`validate`). Neutral value 0 for
  every slider; crop in normalised coordinates of the straightened frame;
  curves as up to 16 points, interpolated monotonically (Fritsch–Carlson).
- **Decode:** `vipsthumbnail` (subprocess, same limits and loader block list as
  thumbnails) writes a binary PPM: EXIF orientation applied exactly once,
  converted to sRGB (`--export-profile=srgb`, the spelling libvips 8.15 to 8.19 accept), alpha dropped, shrunk to the
  preview edge or kept at full size.
- **Edit:** pure Rust (`imgstow_media::edit`) on 32-bit float RGB. Fixed order:
  geometry → white balance and exposure on linear light → tone (levels,
  shadows, highlights, contrast, curves; one look-up table per channel) →
  saturation, vibrance, black and white → noise reduction, sharpening,
  vignette. Detail radii scale with the image size against a 2048 px
  reference, so preview and export match. A neutral recipe returns the input
  unchanged.
- **Encode:** `vips copy` from an 8-bit PPM to JPEG (quality 88, metadata
  stripped). Export formats, 16-bit output, ICC profiles and metadata options
  follow with the export step.
- **Golden tests:** seven recipes on a synthetic picture, committed as 8-bit
  PPM (`crates/media/tests/golden`), tolerance one step per sample;
  regenerated only deliberately (`IMGSTOW_UPDATE_GOLDEN=1`).
- **API:** `POST /assets/{id}/edit-preview` renders without storing anything;
  renders share the thumbnail slots.

## Alternatives considered

- libvips operations for every adjustment (`vips` CLI chains): one process per
  step, no curves or vibrance as single operations, and preview/export
  consistency would depend on libvips versions.
- An image crate (`image`, `fast_image_resize`) in process: new dependencies and
  in-process decoding of untrusted files, against ADR 0003.
- WebGL in the browser: fast previews, but a second implementation for the
  export and no golden tests on the server.

## Consequences

- Rendering is single-threaded per picture. Measured on the development
  machine (release build, every adjustment active, without decode and
  encode): 0.8 s at 2048 × 1536, 7.8 s at 6000 × 4000. The live preview
  therefore defaults to 1280 px; rows can be processed in parallel later
  without changing results.
- Full-resolution renders hold two float copies: limited to 64 MP
  (`EDIT_MAX_PIXELS`); larger pictures are refused with a notice until the
  pipeline works in tiles.
- The decoded picture is 8-bit for 8-bit sources; 16-bit sources (PNG, TIFF,
  RAW) keep 16 bits up to the edit. RAW development stays libvips' default
  (MED-01.2 unverified).
- Changing the pipeline's results is a recipe-format question: either the
  golden files change in a reviewed commit, or a new recipe version keeps the
  old behaviour for old recipes.
