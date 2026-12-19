// Layout math for the virtualized, grouped thumbnail grid. Pure functions, so
// the windowing and navigation logic can be tested without a browser.
import type { Section } from './timeline';

export interface Block {
  start: number;
  count: number;
  /** Top of the section header (or of the items without a header). */
  top: number;
  /** Top of the first item row. */
  itemsTop: number;
  rows: number;
  /** Bottom edge of the block (exclusive), including the gap to the next block. */
  bottom: number;
}

export interface GridLayout {
  columns: number;
  /** Square cell edge in CSS pixels (thumbnail plus gap). */
  cell: number;
  /** Height of a section header (0 without headers). */
  header: number;
  blocks: Block[];
  count: number;
  totalHeight: number;
}

export function layout(
  width: number,
  thumbSize: number,
  sections: readonly Section[],
  gap: number,
  header: number,
): GridLayout {
  const usable = Math.max(0, width);
  const columns = Math.max(1, Math.floor((usable + gap) / (thumbSize + gap)));
  const cell = (usable - gap * (columns - 1)) / columns + gap;
  const blocks: Block[] = [];
  let top = 0;
  let count = 0;
  for (const s of sections) {
    const rows = Math.ceil(s.count / columns);
    const itemsTop = top + header;
    const bottom = itemsTop + rows * cell;
    blocks.push({ start: s.start, count: s.count, top, itemsTop, rows, bottom });
    top = bottom;
    count = s.start + s.count;
  }
  return { columns, cell, header, blocks, count, totalHeight: Math.max(0, top - gap) };
}

/**
 * The list view: one item per row of height `row`. The same windowing and
 * keyboard navigation as the grid apply (one column).
 */
export function listLayout(sections: readonly Section[], row: number, header: number): GridLayout {
  const blocks: Block[] = [];
  let top = 0;
  let count = 0;
  for (const s of sections) {
    const itemsTop = top + header;
    const bottom = itemsTop + s.count * row;
    blocks.push({ start: s.start, count: s.count, top, itemsTop, rows: s.count, bottom });
    top = bottom;
    count = s.start + s.count;
  }
  return { columns: 1, cell: row, header, blocks, count, totalHeight: top };
}

/** Index of the block containing item `index` (binary search). */
export function blockOf(grid: GridLayout, index: number): number {
  let lo = 0;
  let hi = grid.blocks.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (grid.blocks[mid]!.start <= index) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** Index of the block at vertical position `y` (the last one starting at or above it). */
export function blockAt(grid: GridLayout, y: number): number {
  let lo = 0;
  let hi = grid.blocks.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (grid.blocks[mid]!.top <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

export interface Placed {
  index: number;
  top: number;
  left: number;
}

export function position(grid: GridLayout, index: number): Placed {
  const b = grid.blocks[blockOf(grid, index)]!;
  const k = index - b.start;
  return {
    index,
    top: b.itemsTop + Math.floor(k / grid.columns) * grid.cell,
    left: (k % grid.columns) * grid.cell,
  };
}

export interface Visible {
  /** Blocks whose header intersects the window. */
  headers: number[];
  items: Placed[];
  /** Lowest and highest visible item index (-1 when none). */
  first: number;
  last: number;
}

/** Headers and items to render for a scroll position, with `overscan` rows of margin. */
export function visible(grid: GridLayout, scrollTop: number, height: number, overscan = 2): Visible {
  const out: Visible = { headers: [], items: [], first: -1, last: -1 };
  if (grid.blocks.length === 0 || grid.cell <= 0) return out;
  const from = Math.max(0, scrollTop - overscan * grid.cell);
  const to = scrollTop + height + overscan * grid.cell;
  for (let bi = blockAt(grid, from); bi < grid.blocks.length; bi++) {
    const b = grid.blocks[bi]!;
    if (b.top >= to) break;
    if (grid.header > 0 && b.itemsTop > from && b.top < to) out.headers.push(bi);
    const firstRow = Math.max(0, Math.floor((from - b.itemsTop) / grid.cell));
    const lastRow = Math.min(b.rows, Math.ceil((to - b.itemsTop) / grid.cell));
    for (let r = firstRow; r < lastRow; r++) {
      for (let c = 0; c < grid.columns; c++) {
        const k = r * grid.columns + c;
        if (k >= b.count) break;
        const index = b.start + k;
        out.items.push({ index, top: b.itemsTop + r * grid.cell, left: c * grid.cell });
        if (out.first < 0) out.first = index;
        out.last = index;
      }
    }
  }
  return out;
}

/** One row down (or up), keeping the column; crosses into the next (previous) section. */
function step(grid: GridLayout, index: number, down: boolean): number {
  const bi = blockOf(grid, index);
  const b = grid.blocks[bi]!;
  const k = index - b.start;
  const row = Math.floor(k / grid.columns);
  const col = k % grid.columns;
  if (down) {
    if (row + 1 < b.rows) return b.start + Math.min(b.count - 1, k + grid.columns);
    const next = grid.blocks[bi + 1];
    return next ? next.start + Math.min(next.count - 1, col) : index;
  }
  if (row > 0) return index - grid.columns;
  const prev = grid.blocks[bi - 1];
  if (!prev) return index;
  const lastRow = prev.rows - 1;
  return prev.start + Math.min(prev.count - 1, lastRow * grid.columns + col);
}

/**
 * New selection after a navigation key, or null if the key does not navigate.
 * Up and down keep the column and cross section boundaries; a shorter row
 * takes its last item.
 */
export function navigate(key: string, index: number, grid: GridLayout, pageHeight: number): number | null {
  const count = grid.count;
  if (count === 0) return null;
  const last = count - 1;
  const current = Math.min(last, Math.max(0, index));
  const rows = (n: number, down: boolean) => {
    let i = current;
    for (let r = 0; r < n; r++) i = step(grid, i, down);
    return i;
  };
  const pageRows = Math.max(1, Math.floor(pageHeight / grid.cell) - 1);
  switch (key) {
    case 'ArrowRight':
      return Math.min(last, current + 1);
    case 'ArrowLeft':
      return Math.max(0, current - 1);
    case 'ArrowDown':
      return rows(1, true);
    case 'ArrowUp':
      return rows(1, false);
    case 'PageDown':
      return rows(pageRows, true);
    case 'PageUp':
      return rows(pageRows, false);
    case 'Home':
      return 0;
    case 'End':
      return last;
    default:
      return null;
  }
}

/** Scroll position that brings an item into view, or null if it is visible. */
export function scrollToReveal(grid: GridLayout, index: number, scrollTop: number, viewportHeight: number): number | null {
  const { top } = position(grid, index);
  const b = grid.blocks[blockOf(grid, index)]!;
  // Reveal the header too when the item is in the first row of its section.
  const upper = top === b.itemsTop ? b.top : top;
  const bottom = top + grid.cell;
  if (upper < scrollTop) return upper;
  if (bottom > scrollTop + viewportHeight) return Math.max(0, bottom - viewportHeight);
  return null;
}
