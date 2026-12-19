import { describe, expect, it } from 'vitest';
import { clampZoom, MAX_SCALE, zoomAt } from './viewer';

describe('viewer zoom', () => {
  it('keeps the point under the pointer in place', () => {
    const z = zoomAt({ scale: 1, x: 0, y: 0 }, 2, 100, -50);
    // The content point under the pointer, (p - offset) / scale, is the same before and after.
    expect((100 - z.x) / z.scale).toBeCloseTo(100);
    expect((-50 - z.y) / z.scale).toBeCloseTo(-50);
    expect(z.scale).toBe(2);
  });

  it('stays between fitted and the maximum, centred when fitted', () => {
    expect(zoomAt({ scale: 1, x: 0, y: 0 }, 0.5, 30, 30)).toEqual({ scale: 1, x: 0, y: 0 });
    expect(zoomAt({ scale: 6, x: 10, y: 10 }, 4, 0, 0).scale).toBe(MAX_SCALE);
    expect(clampZoom({ scale: 1, x: 40, y: -3 })).toEqual({ scale: 1, x: 0, y: 0 });
  });
});
