// Live histogram (EDIT-01) of what the editor shows: counted from the
// rendered preview in the browser, so it matches the picture exactly.

export const BINS = 64;

export interface Histogram {
  red: number[];
  green: number[];
  blue: number[];
  luminance: number[];
}

/** Counts RGBA pixel data (as from a canvas) into `bins` bins per channel. */
export function histogram(data: Uint8ClampedArray | Uint8Array, bins = BINS): Histogram {
  const h: Histogram = {
    red: new Array(bins).fill(0),
    green: new Array(bins).fill(0),
    blue: new Array(bins).fill(0),
    luminance: new Array(bins).fill(0),
  };
  const bin = (v: number) => Math.min(bins - 1, Math.floor((v * bins) / 256));
  for (let i = 0; i + 3 < data.length; i += 4) {
    const r = data[i]!;
    const g = data[i + 1]!;
    const b = data[i + 2]!;
    h.red[bin(r)]! += 1;
    h.green[bin(g)]! += 1;
    h.blue[bin(b)]! += 1;
    h.luminance[bin(0.2126 * r + 0.7152 * g + 0.0722 * b)]! += 1;
  }
  return h;
}

/** Filled SVG path of one channel in a width×height box, scaled to the highest bin of all channels. */
export function histogramPath(values: number[], max: number, width: number, height: number): string {
  if (max <= 0) return '';
  const step = width / values.length;
  let d = `M0,${height}`;
  values.forEach((v, i) => {
    const y = height - (Math.sqrt(v) / Math.sqrt(max)) * height;
    d += ` L${(i * step).toFixed(1)},${y.toFixed(1)} L${((i + 1) * step).toFixed(1)},${y.toFixed(1)}`;
  });
  return `${d} L${width},${height} Z`;
}

/** Pixel data of an image, scaled down to at most `edge` pixels on the longer side. */
export function imagePixels(image: HTMLImageElement, edge = 256): Uint8ClampedArray | null {
  const scale = Math.min(1, edge / Math.max(image.naturalWidth, image.naturalHeight));
  const w = Math.max(1, Math.round(image.naturalWidth * scale));
  const h = Math.max(1, Math.round(image.naturalHeight * scale));
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(image, 0, 0, w, h);
  return ctx.getImageData(0, 0, w, h).data;
}
