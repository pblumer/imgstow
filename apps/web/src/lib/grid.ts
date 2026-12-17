// Layout math for the virtualized thumbnail grid. Pure functions, so the
// windowing logic can be tested without a browser.

export interface GridLayout {
  columns: number;
  /** Square cell edge in CSS pixels (thumbnail plus gap). */
  cell: number;
  rows: number;
  totalHeight: number;
}

export function layout(width: number, thumbSize: number, count: number, gap: number): GridLayout {
  const usable = Math.max(0, width);
  const columns = Math.max(1, Math.floor((usable + gap) / (thumbSize + gap)));
  const cell = columns > 0 ? (usable - gap * (columns - 1)) / columns + gap : thumbSize + gap;
  const rows = Math.ceil(count / columns);
  return { columns, cell, rows, totalHeight: Math.max(0, rows * cell - gap) };
}

export interface Window {
  /** First item index to render (inclusive). */
  start: number;
  /** Last item index to render (exclusive). */
  end: number;
  /** Vertical offset of the first rendered row. */
  offset: number;
}

/** Items to render for a scroll position, with `overscan` extra rows on both sides. */
export function visibleWindow(
  grid: GridLayout,
  scrollTop: number,
  viewportHeight: number,
  count: number,
  overscan = 2,
): Window {
  if (count === 0 || grid.cell <= 0) return { start: 0, end: 0, offset: 0 };
  const firstRow = Math.max(0, Math.floor(scrollTop / grid.cell) - overscan);
  const lastRow = Math.min(grid.rows, Math.ceil((scrollTop + viewportHeight) / grid.cell) + overscan);
  return {
    start: firstRow * grid.columns,
    end: Math.min(count, lastRow * grid.columns),
    offset: firstRow * grid.cell,
  };
}

/** New selection index after a navigation key, or null if the key does not navigate. */
export function navigate(key: string, index: number, count: number, columns: number, pageRows: number): number | null {
  if (count === 0) return null;
  const last = count - 1;
  const clamp = (i: number) => Math.min(last, Math.max(0, i));
  switch (key) {
    case 'ArrowRight':
      return clamp(index + 1);
    case 'ArrowLeft':
      return clamp(index - 1);
    case 'ArrowDown':
      return clamp(index + columns);
    case 'ArrowUp':
      return clamp(index - columns);
    case 'PageDown':
      return clamp(index + columns * Math.max(1, pageRows));
    case 'PageUp':
      return clamp(index - columns * Math.max(1, pageRows));
    case 'Home':
      return 0;
    case 'End':
      return last;
    default:
      return null;
  }
}

/** Scroll position that brings an item's row into view, or null if it is visible. */
export function scrollToReveal(
  grid: GridLayout,
  index: number,
  scrollTop: number,
  viewportHeight: number,
): number | null {
  const row = Math.floor(index / grid.columns);
  const top = row * grid.cell;
  const bottom = top + grid.cell;
  if (top < scrollTop) return top;
  if (bottom > scrollTop + viewportHeight) return Math.max(0, bottom - viewportHeight);
  return null;
}
