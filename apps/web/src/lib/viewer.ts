// Zoom and pan of the viewer. Offsets are in screen pixels from the centre of
// the stage; scale 1 means "fitted into the stage".

export interface Zoom {
  scale: number;
  x: number;
  y: number;
}

export const MIN_SCALE = 1;
export const MAX_SCALE = 8;

/** Keeps the scale in range; at scale 1 the medium is centred. */
export function clampZoom(zoom: Zoom): Zoom {
  const scale = Math.min(MAX_SCALE, Math.max(MIN_SCALE, zoom.scale));
  if (scale === 1) return { scale, x: 0, y: 0 };
  return { scale, x: zoom.x, y: zoom.y };
}

/**
 * Zooms by `factor` around a point (offset from the stage centre), so the
 * point under the pointer stays where it is.
 */
export function zoomAt(zoom: Zoom, factor: number, px: number, py: number): Zoom {
  const scale = Math.min(MAX_SCALE, Math.max(MIN_SCALE, zoom.scale * factor));
  const ratio = scale / zoom.scale;
  return clampZoom({ scale, x: px - (px - zoom.x) * ratio, y: py - (py - zoom.y) * ratio });
}
