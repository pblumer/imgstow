import { describe, expect, it } from 'vitest';
import { fit, landPath, project, tileUrl, unproject, viewArea, visibleTiles, wrapLongitude } from './geo';

describe('geo', () => {
  it('projects and unprojects Web Mercator', () => {
    expect(project({ lat: 0, lon: 0 }, 0)).toEqual({ x: 128, y: 128 });
    const zurich = { lat: 47.3769, lon: 8.5417 };
    const back = unproject(project(zurich, 12), 12);
    expect(back.lat).toBeCloseTo(zurich.lat, 6);
    expect(back.lon).toBeCloseTo(zurich.lon, 6);
  });

  it('wraps longitudes', () => {
    expect(wrapLongitude(190)).toBe(-170);
    expect(wrapLongitude(-190)).toBe(170);
    expect(wrapLongitude(180)).toBe(180);
  });

  it('describes the visible area for the API', () => {
    expect(viewArea({ lat: 0, lon: 0 }, 0, 1000, 1000)).toBe('-85.051129,-180.000000,85.051129,180.000000');
    const [s, w, n, e] = viewArea({ lat: 47, lon: 8 }, 10, 800, 600).split(',').map(Number);
    expect(s).toBeLessThan(47);
    expect(n).toBeGreaterThan(47);
    expect(w).toBeLessThan(8);
    expect(e).toBeGreaterThan(8);
    // Across the 180° meridian, west is greater than east.
    const wrapped = viewArea({ lat: 0, lon: 179 }, 4, 800, 600).split(',').map(Number);
    expect(wrapped[1]).toBeGreaterThan(wrapped[3] ?? 0);
  });

  it('lists the tiles of a view, wrapping columns around the world', () => {
    // At the 180° meridian, half a tile on each side: columns 1, 0 (wrapped
    // from 2) and 1 (wrapped from 3), rows 0 and 1.
    const tiles = visibleTiles({ lat: 0, lon: 180 }, 1, 512, 256);
    expect(tiles.map((t) => [t.x, t.y, t.left, t.top])).toEqual([
      [1, 0, 0, -128],
      [0, 0, 256, -128],
      [1, 0, 512, -128],
      [1, 1, 0, 128],
      [0, 1, 256, 128],
      [1, 1, 512, 128],
    ]);
    expect(tileUrl('https://t.example/{z}/{x}/{y}.png', { z: 3, x: 4, y: 5 })).toBe('https://t.example/3/4/5.png');
  });

  it('fits points into a view', () => {
    const { zoom, center } = fit([{ lat: 47.37, lon: 8.54 }, { lat: 46.2, lon: 6.14 }], 800, 600, 18);
    expect(zoom).toBeGreaterThan(5);
    expect(zoom).toBeLessThan(10);
    expect(center.lat).toBeGreaterThan(46.2);
    expect(center.lat).toBeLessThan(47.37);
    expect(fit([], 800, 600, 18).zoom).toBe(1);
    expect(fit([{ lat: 47, lon: 8 }], 800, 600, 12).zoom).toBe(12);
  });

  it('draws land as a path', () => {
    const d = landPath([[0, 0, 10, 0, 10, 10]], { lat: 0, lon: 0 }, 0, 256, 256);
    expect(d.startsWith('M128.0 128.0L')).toBe(true);
    expect(d.endsWith('Z')).toBe(true);
  });
});
