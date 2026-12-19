import { describe, expect, it } from 'vitest';
import { blockOf, layout, listLayout, navigate, position, scrollToReveal, visible } from './grid';
import type { Section } from './timeline';

const one = (count: number): Section[] => [{ key: '', start: 0, count }];
// Three sections of 5, 2 and 9 items.
const grouped: Section[] = [
  { key: '2024-03', start: 0, count: 5 },
  { key: '2024-02', start: 5, count: 2 },
  { key: '2024-01', start: 7, count: 9 },
];

describe('layout', () => {
  it('fits as many columns as the width allows', () => {
    const g = layout(990, 160, one(100), 8, 0);
    expect(g.columns).toBe(5); // 6 columns need 6*160 + 5*8 = 1000 px
    expect(g.blocks[0]!.rows).toBe(20);
    expect(g.cell).toBeCloseTo((990 - 32) / 5 + 8);
    expect(layout(1000, 160, one(100), 8, 0).columns).toBe(6);
  });

  it('always has at least one column and handles empty timelines', () => {
    expect(layout(50, 160, one(3), 8, 0).columns).toBe(1);
    const empty = layout(0, 160, [], 8, 40);
    expect([empty.totalHeight, empty.count]).toEqual([0, 0]);
  });

  it('stacks sections with a header above each', () => {
    const g = layout(392, 92, grouped, 8, 40); // 4 columns, cell 100
    expect(g.columns).toBe(4);
    expect(g.cell).toBeCloseTo(100);
    expect(g.blocks.map((b) => [b.top, b.itemsTop, b.rows])).toEqual([
      [0, 40, 2],
      [240, 280, 1],
      [380, 420, 3],
    ]);
    expect(g.totalHeight).toBe(720 - 8);
    expect(g.count).toBe(16);
    expect(position(g, 6)).toEqual({ index: 6, top: 280, left: 100 });
    expect(blockOf(g, 7)).toBe(2);
  });
});

describe('listLayout', () => {
  it('puts one item per row under the section headers', () => {
    const g = listLayout(grouped, 50, 40);
    expect(g.columns).toBe(1);
    expect(g.blocks.map((b) => [b.top, b.itemsTop, b.rows])).toEqual([
      [0, 40, 5],
      [290, 330, 2],
      [430, 470, 9],
    ]);
    expect(g.totalHeight).toBe(920);
    expect(position(g, 6)).toEqual({ index: 6, top: 380, left: 0 });
    // Windowing and keys work as in the grid: down is the next item.
    expect(visible(g, 330, 100, 0).items.map((i) => i.index)).toEqual([5, 6]);
    expect(navigate('ArrowDown', 6, g, 200)).toBe(7);
    expect(navigate('ArrowUp', 5, g, 200)).toBe(4);
  });
});

describe('visible', () => {
  it('renders only items and headers around the viewport', () => {
    const g = layout(1000, 160, one(100_000), 8, 0);
    const v = visible(g, 50_000, 800, 2);
    expect(v.items.length).toBeLessThanOrEqual((Math.ceil(800 / g.cell) + 5) * g.columns);
    expect(v.items[0]!.index % g.columns).toBe(0);
    expect(v.headers).toEqual([]);
    expect(v.first).toBe(v.items[0]!.index);
  });

  it('includes headers of sections in view and clamps to the item count', () => {
    const g = layout(392, 92, grouped, 8, 40);
    const v = visible(g, 0, 2000, 0);
    expect(v.headers).toEqual([0, 1, 2]);
    expect(v.items.map((i) => i.index)).toEqual([...Array(16).keys()]);
    expect([v.first, v.last]).toEqual([0, 15]);
    const lower = visible(g, 430, 100, 0);
    expect(lower.headers).toEqual([]);
    expect(lower.items.map((i) => i.index)).toEqual([7, 8, 9, 10, 11, 12, 13, 14]); // rows 420–620
    expect(visible(layout(392, 92, [], 8, 40), 0, 500)).toEqual({ headers: [], items: [], first: -1, last: -1 });
  });
});

describe('navigate', () => {
  it('moves by cells, rows and pages within one section', () => {
    const g = layout(392, 92, one(10), 8, 0);
    expect(navigate('ArrowRight', 0, g, 300)).toBe(1);
    expect(navigate('ArrowDown', 1, g, 300)).toBe(5);
    expect(navigate('ArrowDown', 9, g, 300)).toBe(9);
    expect(navigate('ArrowDown', 7, g, 300)).toBe(9); // shorter last row
    expect(navigate('ArrowUp', 2, g, 300)).toBe(2);
    expect(navigate('ArrowUp', 6, g, 300)).toBe(2);
    expect(navigate('PageDown', 0, layout(392, 92, one(100), 8, 0), 400)).toBe(12);
    expect(navigate('End', 0, g, 300)).toBe(9);
    expect(navigate('Home', 7, g, 300)).toBe(0);
    expect(navigate('a', 0, g, 300)).toBeNull();
    expect(navigate('ArrowRight', 0, layout(392, 92, [], 8, 0), 300)).toBeNull();
  });

  it('keeps the column across section boundaries', () => {
    const g = layout(392, 92, grouped, 8, 40);
    // Row 2 of section 1 holds item 4 (column 0); down from column 3 of row 1
    // (item 3) goes to section 2, clamped to its 2 items.
    expect(navigate('ArrowDown', 3, g, 300)).toBe(4);
    expect(navigate('ArrowDown', 4, g, 300)).toBe(5);
    expect(navigate('ArrowDown', 6, g, 300)).toBe(8);
    expect(navigate('ArrowUp', 8, g, 300)).toBe(6);
    expect(navigate('ArrowUp', 10, g, 300)).toBe(6); // column 3 → shorter row above
    expect(navigate('ArrowUp', 5, g, 300)).toBe(4);
  });
});

describe('scrollToReveal', () => {
  it('scrolls only when the item is outside the viewport, showing its header', () => {
    const g = layout(1000, 160, one(100), 8, 0);
    expect(scrollToReveal(g, 0, 0, 500)).toBeNull();
    const row = Math.floor(50 / g.columns);
    expect(scrollToReveal(g, 50, 0, 500)).toBeCloseTo((row + 1) * g.cell - 500);
    expect(scrollToReveal(g, 0, 300, 500)).toBe(0);
    const h = layout(392, 92, grouped, 8, 40);
    expect(scrollToReveal(h, 7, 600, 200)).toBe(380); // first row: header included
  });
});
