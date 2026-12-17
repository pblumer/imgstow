import { describe, expect, it } from 'vitest';
import { layout, navigate, scrollToReveal, visibleWindow } from './grid';

describe('layout', () => {
  it('fits as many columns as the width allows', () => {
    const g = layout(990, 160, 100, 8);
    expect(g.columns).toBe(5); // 6 columns need 6*160 + 5*8 = 1000 px
    expect(g.rows).toBe(20);
    expect(g.cell).toBeCloseTo((990 - 32) / 5 + 8);
    expect(layout(1000, 160, 100, 8).columns).toBe(6);
  });

  it('always has at least one column', () => {
    expect(layout(50, 160, 3, 8).columns).toBe(1);
    expect(layout(0, 160, 0, 8).totalHeight).toBe(0);
  });
});

describe('visibleWindow', () => {
  it('renders only the rows around the viewport', () => {
    const g = layout(1000, 160, 100_000, 8);
    const w = visibleWindow(g, 50_000, 800, 100_000, 2);
    expect(w.end - w.start).toBeLessThanOrEqual((Math.ceil(800 / g.cell) + 5) * g.columns);
    expect(w.offset).toBe(Math.floor(w.start / g.columns) * g.cell);
    expect(w.start % g.columns).toBe(0);
  });

  it('clamps to the item count', () => {
    const g = layout(1000, 160, 7, 8);
    expect(visibleWindow(g, 0, 5000, 7)).toEqual({ start: 0, end: 7, offset: 0 });
    expect(visibleWindow(g, 0, 500, 0)).toEqual({ start: 0, end: 0, offset: 0 });
  });
});

describe('navigate', () => {
  it('moves by cells, rows and pages and stays in range', () => {
    expect(navigate('ArrowRight', 0, 10, 4, 3)).toBe(1);
    expect(navigate('ArrowDown', 1, 10, 4, 3)).toBe(5);
    expect(navigate('ArrowDown', 9, 10, 4, 3)).toBe(9);
    expect(navigate('ArrowUp', 2, 10, 4, 3)).toBe(0);
    expect(navigate('PageDown', 0, 100, 4, 3)).toBe(12);
    expect(navigate('End', 0, 10, 4, 3)).toBe(9);
    expect(navigate('Home', 7, 10, 4, 3)).toBe(0);
    expect(navigate('a', 0, 10, 4, 3)).toBeNull();
    expect(navigate('ArrowRight', 0, 0, 4, 3)).toBeNull();
  });
});

describe('scrollToReveal', () => {
  it('scrolls only when the row is outside the viewport', () => {
    const g = layout(1000, 160, 100, 8);
    expect(scrollToReveal(g, 0, 0, 500)).toBeNull();
    const row = Math.floor(50 / g.columns);
    expect(scrollToReveal(g, 50, 0, 500)).toBeCloseTo((row + 1) * g.cell - 500);
    expect(scrollToReveal(g, 0, 300, 500)).toBe(0);
  });
});
