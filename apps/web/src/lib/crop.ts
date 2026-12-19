// Crop rectangle editing in normalised coordinates (0 … 1) of the frame the
// crop applies to (after turns, flips and straightening).
import type { CropRect } from './api-types';

export type Handle = 'move' | 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';

/** Smallest side of a crop, as a share of the frame (the server's minimum is 1 %). */
export const MIN_SIDE = 0.02;

export const FULL: CropRect = { x: 0, y: 0, width: 1, height: 1 };

/**
 * The crop after dragging `handle` by (dx, dy) (normalised). With `aspect`
 * (width / height in pixels) the rectangle keeps that shape; `frame` is the
 * frame's width / height in pixels.
 */
export function dragCrop(start: CropRect, handle: Handle, dx: number, dy: number, aspect: number | null, frame: number): CropRect {
  if (handle === 'move') {
    return {
      ...start,
      x: clamp(start.x + dx, 0, 1 - start.width),
      y: clamp(start.y + dy, 0, 1 - start.height),
    };
  }
  let left = start.x;
  let top = start.y;
  let right = start.x + start.width;
  let bottom = start.y + start.height;
  if (handle.includes('w')) left = clamp(left + dx, 0, right - MIN_SIDE);
  if (handle.includes('e')) right = clamp(right + dx, left + MIN_SIDE, 1);
  if (handle.includes('n')) top = clamp(top + dy, 0, bottom - MIN_SIDE);
  if (handle.includes('s')) bottom = clamp(bottom + dy, top + MIN_SIDE, 1);
  let rect = { x: left, y: top, width: right - left, height: bottom - top };
  if (aspect) rect = fitAspect(rect, handle, aspect, frame);
  return rect;
}

/** Shrinks the rectangle to the aspect ratio, anchored opposite the handle. */
function fitAspect(rect: CropRect, handle: Handle, aspect: number, frame: number): CropRect {
  // Normalised width / height that gives the pixel aspect.
  const ratio = aspect / frame;
  let { width, height } = rect;
  const horizontalOnly = handle === 'e' || handle === 'w';
  const verticalOnly = handle === 'n' || handle === 's';
  if (horizontalOnly) height = width / ratio;
  else if (verticalOnly) width = height * ratio;
  else if (width / height > ratio) width = height * ratio;
  else height = width / ratio;
  // Stay inside the frame.
  const maxW = handle.includes('w') ? rect.x + rect.width : 1 - rect.x;
  const maxH = handle.includes('n') ? rect.y + rect.height : 1 - rect.y;
  if (width > maxW) {
    width = maxW;
    height = width / ratio;
  }
  if (height > maxH) {
    height = maxH;
    width = height * ratio;
  }
  const x = handle.includes('w') ? rect.x + rect.width - width : rect.x;
  const y = handle.includes('n') ? rect.y + rect.height - height : rect.y;
  return { x, y, width, height };
}

/** The largest centred crop with the aspect ratio. */
export function centredCrop(aspect: number, frame: number): CropRect {
  const ratio = aspect / frame;
  const width = ratio >= 1 ? 1 : ratio;
  const height = ratio >= 1 ? 1 / ratio : 1;
  return { x: (1 - width) / 2, y: (1 - height) / 2, width, height };
}

/** A crop that covers the whole frame is no crop. */
export function isFull(rect: CropRect | null): boolean {
  return !rect || (rect.x <= 1e-4 && rect.y <= 1e-4 && rect.width >= 1 - 1e-4 && rect.height >= 1 - 1e-4);
}

/** Rounded to 1/10000, inside the frame, as the server validates it. */
export function tidy(rect: CropRect): CropRect {
  const r = (v: number) => Math.round(v * 10000) / 10000;
  const x = r(clamp(rect.x, 0, 1 - MIN_SIDE));
  const y = r(clamp(rect.y, 0, 1 - MIN_SIDE));
  return { x, y, width: r(clamp(rect.width, MIN_SIDE, 1 - x)), height: r(clamp(rect.height, MIN_SIDE, 1 - y)) };
}

function clamp(v: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, v));
}
