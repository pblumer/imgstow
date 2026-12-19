import { describe, expect, it } from 'vitest';
import { autoTone, flip, neutralRecipe, normalize, presetFileName, rotate, SLIDERS, withLook, withSlider } from './recipe';

describe('recipes in the editor', () => {
  it('fill every section from a sparse server recipe', () => {
    const r = normalize({ version: 1, light: { exposure: 1.5, contrast: null }, geometry: null });
    expect(r.light.exposure).toBe(1.5);
    expect(r.light.contrast).toBe(0);
    expect(r.geometry.crop).toBeNull();
    expect(r.curves.master).toEqual([]);
    expect(normalize(null)).toEqual(neutralRecipe());
  });

  it('clamp and round slider values to their step', () => {
    const exposure = SLIDERS.light[0]!;
    expect(withSlider(neutralRecipe(), exposure, 7).light.exposure).toBe(5);
    expect(withSlider(neutralRecipe(), exposure, 0.333).light.exposure).toBe(0.35);
    expect(withSlider(neutralRecipe(), SLIDERS.light[1]!, Number.NaN).light.contrast).toBe(0);
  });

  it('turn the crop with the picture; four turns are the identity', () => {
    let r = neutralRecipe();
    r.geometry.crop = { x: 0.1, y: 0.2, width: 0.3, height: 0.4 };
    const once = rotate(r, true);
    expect(once.geometry.quarter_turns).toBe(1);
    expect(once.geometry.crop).toEqual({ x: 1 - 0.2 - 0.4, y: 0.1, width: 0.4, height: 0.3 });
    expect(rotate(once, false)).toEqual(r);
    for (let i = 0; i < 4; i++) r = rotate(r, true);
    expect(r.geometry.quarter_turns).toBe(0);
    expect(r.geometry.crop!.x).toBeCloseTo(0.1);
  });

  it('flip the crop and the tilt, and turn a flipped picture the visible way', () => {
    const r = neutralRecipe();
    r.geometry.straighten = 5;
    r.geometry.crop = { x: 0.1, y: 0, width: 0.5, height: 1 };
    const f = flip(r, true);
    expect(f.geometry.flip_horizontal).toBe(true);
    expect(f.geometry.straighten).toBe(-5);
    expect(f.geometry.crop!.x).toBeCloseTo(0.4);
    // One flip: a clockwise turn on screen is a counter-clockwise turn before the flip.
    expect(rotate(f, true).geometry.quarter_turns).toBe(3);
  });

  it('auto tone sets black and white points from the histogram percentiles', () => {
    const lum = new Array(64).fill(0);
    lum[8] = 1000; // the darkest values sit at 8/63
    lum[40] = 1000;
    lum[55] = 1000; // the brightest at 55/63
    const r = autoTone(neutralRecipe(), lum);
    expect(r.light.blacks).toBe(Math.round((-8 / 63 / 0.15) * 100));
    expect(r.light.whites).toBe(Math.round(((1 - 55 / 63) / 0.15) * 100));
  });
});

describe('presets', () => {
  it('replace the look and keep the photo’s geometry', () => {
    const photo = neutralRecipe();
    photo.geometry.quarter_turns = 1;
    photo.geometry.crop = { x: 0, y: 0, width: 0.5, height: 1 };
    photo.light.contrast = 40;
    const look = { version: 1, light: { exposure: 1 }, color: { black_and_white: true } } as never;
    const next = withLook(photo, look);
    expect(next.geometry).toEqual(photo.geometry);
    expect(next.geometry).not.toBe(photo.geometry);
    expect(next.light.exposure).toBe(1);
    expect(next.light.contrast).toBe(0);
    expect(next.color.black_and_white).toBe(true);
  });

  it('get safe file names', () => {
    expect(presetFileName('Warm & soft')).toBe('Warm-soft.imgstow-preset.json');
    expect(presetFileName('«»')).toBe('preset.imgstow-preset.json');
  });
});
