// Tone curves as the render engine interpolates them (monotone cubic,
// Fritsch–Carlson; see crates/media/src/edit.rs `curve`), for drawing the
// curve the user edits.
import type { CurvePoint } from './api-types';

export const MAX_POINTS = 16;

export function curve(points: CurvePoint[]): (x: number) => number {
  const xs = points.map((q) => q.x);
  const ys = points.map((q) => q.y);
  if (xs.length === 0 || xs[0]! > 0) {
    xs.unshift(0);
    ys.unshift(0);
  }
  if (xs[xs.length - 1]! < 1) {
    xs.push(1);
    ys.push(1);
  }
  const n = xs.length;
  const at = (list: number[], i: number) => list[i]!;
  const slopes = xs.slice(1).map((x, i) => (at(ys, i + 1) - at(ys, i)) / (x - at(xs, i)));
  const t = new Array<number>(n).fill(0);
  t[0] = at(slopes, 0);
  t[n - 1] = at(slopes, n - 2);
  for (let i = 1; i < n - 1; i++) {
    const before = at(slopes, i - 1);
    const after = at(slopes, i);
    t[i] = before * after <= 0 ? 0 : (before + after) / 2;
  }
  for (let i = 0; i < n - 1; i++) {
    const slope = at(slopes, i);
    if (slope === 0) {
      t[i] = 0;
      t[i + 1] = 0;
      continue;
    }
    const a = at(t, i) / slope;
    const b = at(t, i + 1) / slope;
    const s = a * a + b * b;
    if (s > 9) {
      const k = 3 / Math.sqrt(s);
      t[i] = k * a * slope;
      t[i + 1] = k * b * slope;
    }
  }
  return (xIn: number) => {
    const x = Math.min(1, Math.max(0, xIn));
    let i = 0;
    while (i < n - 2 && at(xs, i + 1) <= x) i++;
    const x0 = at(xs, i);
    const y0 = at(ys, i);
    const y1 = at(ys, i + 1);
    const h = at(xs, i + 1) - x0;
    const u = (x - x0) / h;
    const u2 = u * u;
    const u3 = u2 * u;
    const y =
      (2 * u3 - 3 * u2 + 1) * y0 +
      (u3 - 2 * u2 + u) * h * at(t, i) +
      (-2 * u3 + 3 * u2) * y1 +
      (u3 - u2) * h * at(t, i + 1);
    return Math.min(1, Math.max(0, y));
  };
}

/** Inserts or moves a point, keeping x strictly increasing; returns the new list and the point's index. */
export function placePoint(points: CurvePoint[], index: number | null, x: number, y: number): [CurvePoint[], number] {
  const r = (v: number) => Math.round(Math.min(1, Math.max(0, v)) * 1000) / 1000;
  const list = points.map((p) => ({ ...p }));
  if (index === null) {
    if (list.length >= MAX_POINTS || list.some((p) => Math.abs(p.x - r(x)) < 0.01)) return [list, -1];
    list.push({ x: r(x), y: r(y) });
    list.sort((a, b) => a.x - b.x);
    return [list, list.findIndex((p) => p.x === r(x))];
  }
  const lo = index > 0 ? list[index - 1]!.x + 0.01 : 0;
  const hi = index < list.length - 1 ? list[index + 1]!.x - 0.01 : 1;
  list[index] = { x: r(Math.min(hi, Math.max(lo, x))), y: r(y) };
  return [list, index];
}

/** SVG path of the curve in a size×size box (y up). */
export function curvePath(points: CurvePoint[], size: number, steps = 64): string {
  const f = curve(points);
  const parts: string[] = [];
  for (let i = 0; i <= steps; i++) {
    const x = i / steps;
    parts.push(`${i === 0 ? 'M' : 'L'}${(x * size).toFixed(1)},${((1 - f(x)) * size).toFixed(1)}`);
  }
  return parts.join(' ');
}
