// Web Mercator maths for the map view (LIB-02.6, ADR 0040). World pixels at
// zoom z span 256 · 2^z in both directions; x grows east, y grows south.

export const TILE = 256;
/** Latitudes beyond this are not shown in Web Mercator. */
export const MAX_LATITUDE = 85.05112878;

export interface Point {
  x: number;
  y: number;
}

export interface LatLon {
  lat: number;
  lon: number;
}

export function worldSize(zoom: number): number {
  return TILE * 2 ** zoom;
}

export function project({ lat, lon }: LatLon, zoom: number): Point {
  const size = worldSize(zoom);
  const phi = (Math.max(-MAX_LATITUDE, Math.min(MAX_LATITUDE, lat)) * Math.PI) / 180;
  return {
    x: ((lon + 180) / 360) * size,
    y: ((1 - Math.log(Math.tan(phi) + 1 / Math.cos(phi)) / Math.PI) / 2) * size,
  };
}

export function unproject({ x, y }: Point, zoom: number): LatLon {
  const size = worldSize(zoom);
  const lon = (x / size) * 360 - 180;
  const n = Math.PI - (2 * Math.PI * y) / size;
  const lat = (180 / Math.PI) * Math.atan(Math.sinh(n));
  return { lat, lon: wrapLongitude(lon) };
}

export function wrapLongitude(lon: number): number {
  const wrapped = ((((lon + 180) % 360) + 360) % 360) - 180;
  return wrapped === -180 && lon > 0 ? 180 : wrapped;
}

export function clampLatitude(lat: number): number {
  return Math.max(-MAX_LATITUDE, Math.min(MAX_LATITUDE, lat));
}

/** The visible area as the API's `south,west,north,east`; the whole width of
 *  the world when the view is wider than it. */
export function viewArea(center: LatLon, zoom: number, width: number, height: number): string {
  const c = project(center, zoom);
  const top = unproject({ x: c.x, y: Math.max(0, c.y - height / 2) }, zoom).lat;
  const bottom = unproject({ x: c.x, y: Math.min(worldSize(zoom), c.y + height / 2) }, zoom).lat;
  let west = -180;
  let east = 180;
  if (width < worldSize(zoom)) {
    west = unproject({ x: c.x - width / 2, y: c.y }, zoom).lon;
    east = unproject({ x: c.x + width / 2, y: c.y }, zoom).lon;
  }
  const f = (v: number) => v.toFixed(6);
  return `${f(Math.max(-90, bottom))},${f(west)},${f(Math.min(90, top))},${f(east)}`;
}

export interface Tile {
  key: string;
  z: number;
  /** Tile column within the world (wrapped) and row. */
  x: number;
  y: number;
  /** Position of its top-left corner in the view, in pixels. */
  left: number;
  top: number;
}

/** Tiles covering the view, repeating the world east and west. */
export function visibleTiles(center: LatLon, zoom: number, width: number, height: number): Tile[] {
  const c = project(center, zoom);
  const originX = c.x - width / 2;
  const originY = c.y - height / 2;
  const count = 2 ** zoom;
  const tiles: Tile[] = [];
  const firstX = Math.floor(originX / TILE);
  const lastX = Math.floor((originX + width) / TILE);
  const firstY = Math.max(0, Math.floor(originY / TILE));
  const lastY = Math.min(count - 1, Math.floor((originY + height) / TILE));
  for (let ty = firstY; ty <= lastY; ty++) {
    for (let tx = firstX; tx <= lastX; tx++) {
      const x = ((tx % count) + count) % count;
      tiles.push({ key: `${zoom}/${tx}/${ty}`, z: zoom, x, y: ty, left: tx * TILE - originX, top: ty * TILE - originY });
    }
  }
  return tiles;
}

export function tileUrl(template: string, tile: Pick<Tile, 'z' | 'x' | 'y'>): string {
  return template.replace('{z}', String(tile.z)).replace('{x}', String(tile.x)).replace('{y}', String(tile.y));
}

/** The zoom (and centre) that shows all points in a view of the given size. */
export function fit(points: LatLon[], width: number, height: number, maxZoom: number): { center: LatLon; zoom: number } {
  if (points.length === 0) return { center: { lat: 30, lon: 0 }, zoom: 1 };
  const lats = points.map((p) => clampLatitude(p.lat));
  const lons = points.map((p) => p.lon);
  const box = { south: Math.min(...lats), north: Math.max(...lats), west: Math.min(...lons), east: Math.max(...lons) };
  for (let zoom = maxZoom; zoom > 0; zoom--) {
    const sw = project({ lat: box.south, lon: box.west }, zoom);
    const ne = project({ lat: box.north, lon: box.east }, zoom);
    if (ne.x - sw.x <= width * 0.8 && sw.y - ne.y <= height * 0.8) {
      return { center: unproject({ x: (sw.x + ne.x) / 2, y: (sw.y + ne.y) / 2 }, zoom), zoom };
    }
  }
  return { center: { lat: (box.south + box.north) / 2, lon: (box.west + box.east) / 2 }, zoom: 0 };
}

/** SVG path of land rings (flat lon, lat lists) for a view, repeated east and
 *  west so the world wraps. */
export function landPath(rings: readonly (readonly number[])[], center: LatLon, zoom: number, width: number, height: number): string {
  const c = project(center, zoom);
  const originX = c.x - width / 2;
  const originY = c.y - height / 2;
  const size = worldSize(zoom);
  const copies: number[] = [];
  for (let k = Math.floor(originX / size); k <= Math.floor((originX + width) / size); k++) copies.push(k);
  const parts: string[] = [];
  for (const k of copies) {
    for (const ring of rings) {
      let d = '';
      for (let i = 0; i < ring.length; i += 2) {
        const p = project({ lat: ring[i + 1] ?? 0, lon: ring[i] ?? 0 }, zoom);
        d += `${i === 0 ? 'M' : 'L'}${(p.x + k * size - originX).toFixed(1)} ${(p.y - originY).toFixed(1)}`;
      }
      parts.push(d + 'Z');
    }
  }
  return parts.join('');
}
