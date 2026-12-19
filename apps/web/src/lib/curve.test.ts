import { describe, expect, it } from 'vitest';
import { curve, curvePath, placePoint } from './curve';
import { histogram, histogramPath } from './histogram';

describe('tone curves', () => {
  it('pass through their points, keep the ends and stay monotonic', () => {
    const f = curve([
      { x: 0.25, y: 0.15 },
      { x: 0.75, y: 0.85 },
    ]);
    expect(f(0.25)).toBeCloseTo(0.15, 6);
    expect(f(0)).toBe(0);
    expect(f(1)).toBe(1);
    let last = -1;
    for (let i = 0; i <= 100; i++) {
      const v = f(i / 100);
      expect(v).toBeGreaterThanOrEqual(last - 1e-9);
      last = v;
    }
    expect(curve([])(0.37)).toBeCloseTo(0.37);
    expect(curvePath([], 100, 2)).toBe('M0.0,100.0 L50.0,50.0 L100.0,0.0');
  });

  it('insert points in order and keep x strictly increasing when moving', () => {
    const [first] = placePoint([], null, 0.5, 0.6);
    let [points] = placePoint(first, null, 0.2, 0.1);
    const i = placePoint(first, null, 0.2, 0.1)[1];
    expect(points.map((p) => p.x)).toEqual([0.2, 0.5]);
    expect(i).toBe(0);
    [points] = placePoint(points, 0, 0.9, 0.3);
    expect(points[0]!.x).toBeCloseTo(0.49);
    expect(placePoint(points, null, 0.495, 0.5)[1]).toBe(-1);
  });
});

describe('histogram', () => {
  it('counts channels and luminance', () => {
    const data = new Uint8Array([255, 0, 0, 255, 0, 0, 0, 255]);
    const h = histogram(data, 4);
    expect(h.red).toEqual([1, 0, 0, 1]);
    expect(h.blue).toEqual([2, 0, 0, 0]);
    expect(h.luminance).toEqual([2, 0, 0, 0]);
    expect(histogramPath([0, 4], 4, 10, 10)).toContain('L5.0,0.0');
  });
});
