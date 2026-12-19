import { describe, expect, it } from 'vitest';
import { centredCrop, dragCrop, FULL, isFull, MIN_SIDE, tidy } from './crop';

describe('crop editing', () => {
  it('moves inside the frame and resizes from an edge', () => {
    const start = { x: 0.2, y: 0.2, width: 0.5, height: 0.5 };
    expect(dragCrop(start, 'move', 0.5, -0.5, null, 1.5)).toEqual({ x: 0.5, y: 0, width: 0.5, height: 0.5 });
    const e = dragCrop(start, 'e', 0.1, 0, null, 1.5);
    expect(e.width).toBeCloseTo(0.6);
    const tiny = dragCrop(start, 'w', 1, 0, null, 1.5);
    expect(tiny.width).toBeCloseTo(MIN_SIDE);
  });

  it('keeps an aspect ratio in pixels', () => {
    // Frame 3:2; a 1:1 crop has normalised width/height = 2/3.
    const r = dragCrop({ x: 0, y: 0, width: 0.5, height: 0.5 }, 'se', 0.3, 0.1, 1, 1.5);
    expect((r.width * 1.5) / r.height).toBeCloseTo(1);
    expect(r.x + r.width).toBeLessThanOrEqual(1);
    const c = centredCrop(16 / 9, 1.5);
    expect((c.width * 1.5) / c.height).toBeCloseTo(16 / 9);
    expect(c.width).toBe(1);
  });

  it('treats a full-frame crop as none and tidies values for the server', () => {
    expect(isFull(FULL)).toBe(true);
    expect(isFull(null)).toBe(true);
    expect(isFull({ x: 0.1, y: 0, width: 0.9, height: 1 })).toBe(false);
    expect(tidy({ x: 0.123456, y: -0.1, width: 2, height: 0.5 })).toEqual({ x: 0.1235, y: 0, width: 0.8765, height: 0.5 });
  });
});
