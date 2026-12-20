// Edit recipes in the editor (EDIT-01). The server expects every section of
// a recipe to be present (only `crop` may be null), so the editor always works
// on complete recipes.
import type { CropRect, CurvePoint, EditRecipe } from './api-types';

export interface FullRecipe {
  version: number;
  geometry: {
    quarter_turns: number;
    flip_horizontal: boolean;
    flip_vertical: boolean;
    straighten: number;
    crop: CropRect | null;
  };
  light: { exposure: number; contrast: number; highlights: number; shadows: number; whites: number; blacks: number };
  color: { temperature: number; tint: number; saturation: number; vibrance: number; black_and_white: boolean };
  curves: { master: CurvePoint[]; red: CurvePoint[]; green: CurvePoint[]; blue: CurvePoint[] };
  detail: { sharpen: number; noise_reduction: number; vignette: number };
}

export type Channel = keyof FullRecipe['curves'];

/** A deep copy; works on reactive proxies too (structuredClone does not). */
function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export function neutralRecipe(): FullRecipe {
  return {
    version: 1,
    geometry: { quarter_turns: 0, flip_horizontal: false, flip_vertical: false, straighten: 0, crop: null },
    light: { exposure: 0, contrast: 0, highlights: 0, shadows: 0, whites: 0, blacks: 0 },
    color: { temperature: 0, tint: 0, saturation: 0, vibrance: 0, black_and_white: false },
    curves: { master: [], red: [], green: [], blue: [] },
    detail: { sharpen: 0, noise_reduction: 0, vignette: 0 },
  };
}

/** A complete copy of a recipe as the server returns it (nulls become neutral values). */
export function normalize(recipe: EditRecipe | null | undefined): FullRecipe {
  const out = neutralRecipe();
  if (!recipe) return out;
  out.version = recipe.version;
  const sections = ['geometry', 'light', 'color', 'detail'] as const;
  for (const section of sections) {
    const given = (recipe[section] ?? {}) as Record<string, unknown>;
    const target = out[section] as Record<string, unknown>;
    for (const key of Object.keys(target)) {
      const value = given[key];
      if (value !== null && value !== undefined) target[key] = clone(value);
    }
  }
  for (const channel of ['master', 'red', 'green', 'blue'] as const) {
    out.curves[channel] = (recipe.curves?.[channel] ?? []).map((p) => ({ x: p.x, y: p.y }));
  }
  return out;
}

/** `current` with the look of a preset: the geometry stays, everything else is replaced (ADR 0037). */
export function withLook(current: FullRecipe, look: EditRecipe): FullRecipe {
  return { ...normalize(look), version: current.version, geometry: clone(current.geometry) };
}

/** The file name of a downloaded preset. */
export function presetFileName(name: string): string {
  const stem = name.replace(/[^A-Za-z0-9_-]+/g, '-').replace(/^-+|-+$/g, '');
  return `${stem || 'preset'}.imgstow-preset.json`;
}

export function sameRecipe(a: FullRecipe, b: FullRecipe): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** A slider of the editor: where its value lives, range, step, unit. */
export interface SliderSpec {
  section: 'light' | 'color' | 'detail' | 'geometry';
  key: string;
  min: number;
  max: number;
  step: number;
  /** Shown after the number: EV, °, or nothing for −100 … +100. */
  unit?: string;
}

export const SLIDERS: Record<'light' | 'color' | 'detail', SliderSpec[]> = {
  light: [
    { section: 'light', key: 'exposure', min: -5, max: 5, step: 0.05, unit: 'EV' },
    { section: 'light', key: 'contrast', min: -100, max: 100, step: 1 },
    { section: 'light', key: 'highlights', min: -100, max: 100, step: 1 },
    { section: 'light', key: 'shadows', min: -100, max: 100, step: 1 },
    { section: 'light', key: 'whites', min: -100, max: 100, step: 1 },
    { section: 'light', key: 'blacks', min: -100, max: 100, step: 1 },
  ],
  color: [
    { section: 'color', key: 'temperature', min: -100, max: 100, step: 1 },
    { section: 'color', key: 'tint', min: -100, max: 100, step: 1 },
    { section: 'color', key: 'saturation', min: -100, max: 100, step: 1 },
    { section: 'color', key: 'vibrance', min: -100, max: 100, step: 1 },
  ],
  detail: [
    { section: 'detail', key: 'sharpen', min: 0, max: 100, step: 1 },
    { section: 'detail', key: 'noise_reduction', min: 0, max: 100, step: 1 },
    { section: 'detail', key: 'vignette', min: -100, max: 100, step: 1 },
  ],
};

export const STRAIGHTEN: SliderSpec = { section: 'geometry', key: 'straighten', min: -45, max: 45, step: 0.1, unit: '°' };

export function sliderValue(recipe: FullRecipe, spec: SliderSpec): number {
  return (recipe[spec.section] as unknown as Record<string, number>)[spec.key] ?? 0;
}

/** A copy of the recipe with one slider set (clamped and rounded to its step). */
export function withSlider(recipe: FullRecipe, spec: SliderSpec, value: number): FullRecipe {
  const next = clone(recipe);
  const v = Number.isFinite(value) ? Math.min(spec.max, Math.max(spec.min, value)) : 0;
  const rounded = Math.round(v / spec.step) * spec.step;
  (next[spec.section] as unknown as Record<string, number>)[spec.key] = Number(rounded.toFixed(4));
  return next;
}

/** Turns by a quarter; `clockwise` false turns the other way. A crop turns with the picture. */
export function rotate(recipe: FullRecipe, clockwise: boolean): FullRecipe {
  const next = clone(recipe);
  const g = next.geometry;
  // Flips apply after the turn, so turning a flipped picture the other way
  // keeps what the user sees consistent.
  const flipped = g.flip_horizontal !== g.flip_vertical;
  const cw = flipped ? !clockwise : clockwise;
  g.quarter_turns = (g.quarter_turns + (cw ? 1 : 3)) % 4;
  if (g.crop) {
    const c = g.crop;
    g.crop = round(
      clockwise
        ? { x: 1 - c.y - c.height, y: c.x, width: c.height, height: c.width }
        : { x: c.y, y: 1 - c.x - c.width, width: c.height, height: c.width },
    );
  }
  return next;
}

function round(c: CropRect): CropRect {
  const r = (v: number) => Math.round(v * 1e6) / 1e6;
  return { x: r(c.x), y: r(c.y), width: r(c.width), height: r(c.height) };
}

export function flip(recipe: FullRecipe, horizontal: boolean): FullRecipe {
  const next = clone(recipe);
  const g = next.geometry;
  if (horizontal) g.flip_horizontal = !g.flip_horizontal;
  else g.flip_vertical = !g.flip_vertical;
  // The pipeline flips before it straightens: a mirrored tilt is the opposite angle.
  g.straighten = g.straighten === 0 ? 0 : -g.straighten;
  if (g.crop) {
    const c = g.crop;
    g.crop = round(horizontal ? { ...c, x: 1 - c.x - c.width } : { ...c, y: 1 - c.y - c.height });
  }
  return next;
}

/**
 * Classic automatic tone (EDIT-01: traceable, no AI): black and white points
 * at the 0.5 % and 99.5 % luminance percentiles of the unedited picture.
 */
export function autoTone(recipe: FullRecipe, luminance: number[]): FullRecipe {
  const total = luminance.reduce((a, b) => a + b, 0);
  const next = clone(recipe);
  if (total === 0) return next;
  const percentile = (share: number) => {
    let seen = 0;
    for (let i = 0; i < luminance.length; i++) {
      seen += luminance[i]!;
      if (seen >= total * share) return i / (luminance.length - 1);
    }
    return 1;
  };
  const low = percentile(0.005);
  const high = percentile(0.995);
  // The editor's levels: black point = −0.15 · blacks, white point = 1 − 0.15 · whites (per 100).
  const clamp = (v: number) => Math.round(Math.min(100, Math.max(-100, v)));
  next.light.blacks = clamp((-low / 0.15) * 100);
  next.light.whites = clamp(((1 - high) / 0.15) * 100);
  return next;
}

// ------------------------------------------------------------------ videos

/** Shortest clip a trim may leave (the server's MIN_CLIP_MS). */
export const MIN_CLIP_MS = 100;

/** A video's edit (VID-01.2): trim, sound, quarter turns and flips. */
export interface VideoRecipe extends FullRecipe {
  video: { trim_start_ms: number; trim_end_ms: number | null; mute: boolean };
}

export function neutralVideoRecipe(): VideoRecipe {
  return { ...neutralRecipe(), video: { trim_start_ms: 0, trim_end_ms: null, mute: false } };
}

/** A complete video recipe from the server's (missing parts are neutral). */
export function normalizeVideo(recipe: EditRecipe | null | undefined): VideoRecipe {
  const out: VideoRecipe = { ...normalize(recipe), video: neutralVideoRecipe().video };
  const v = recipe?.video;
  if (v) {
    out.video.trim_start_ms = v.trim_start_ms ?? 0;
    out.video.trim_end_ms = v.trim_end_ms ?? null;
    out.video.mute = v.mute ?? false;
  }
  return out;
}

/**
 * Sets the clip's start or end (milliseconds), kept inside the video and at
 * least {@link MIN_CLIP_MS} long; an end at the very end of the video is
 * stored as "to the end" (null).
 */
export function withTrim(recipe: VideoRecipe, edge: 'start' | 'end', ms: number, durationMs: number): VideoRecipe {
  const next = clone(recipe);
  const v = next.video;
  const end = v.trim_end_ms ?? durationMs;
  const at = Math.round(Number.isFinite(ms) ? ms : 0);
  if (edge === 'start') {
    v.trim_start_ms = Math.max(0, Math.min(at, end - MIN_CLIP_MS));
  } else {
    const wanted = Math.min(durationMs, Math.max(at, v.trim_start_ms + MIN_CLIP_MS));
    v.trim_end_ms = wanted >= durationMs ? null : wanted;
  }
  return next;
}

/** The part of the video that is kept, in seconds. */
export function clipRange(recipe: VideoRecipe, durationMs: number): { start: number; end: number } {
  return { start: recipe.video.trim_start_ms / 1000, end: (recipe.video.trim_end_ms ?? durationMs) / 1000 };
}

/** CSS transform showing a recipe's turns (clockwise) and then flips. */
export function videoTransform(recipe: FullRecipe): string {
  const g = recipe.geometry;
  const parts: string[] = [];
  // CSS applies the rightmost function first: flips after the turn means
  // they stand left of the rotation.
  if (g.flip_horizontal) parts.push('scaleX(-1)');
  if (g.flip_vertical) parts.push('scaleY(-1)');
  if (g.quarter_turns % 4) parts.push(`rotate(${(g.quarter_turns % 4) * 90}deg)`);
  return parts.join(' ') || 'none';
}

/** Formats milliseconds as m:ss.t (or h:mm:ss.t). */
export function formatClipTime(ms: number): string {
  const tenths = Math.floor(Math.max(0, ms) / 100);
  const t = tenths % 10;
  const s = Math.floor(tenths / 10) % 60;
  const m = Math.floor(tenths / 600) % 60;
  const h = Math.floor(tenths / 36000);
  const ss = String(s).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}.${t}` : `${m}:${ss}.${t}`;
}
