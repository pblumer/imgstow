import type { Locale } from './messages';

/** Byte count with binary units, e.g. "4.2 MB" (units as commonly shown by file managers). */
export function formatBytes(locale: Locale, bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value)} ${units[unit]}`;
}

/** Milliseconds of a processing time: one decimal below 10 ms, whole above. */
export function formatMs(locale: Locale, ms: number): string {
  const digits = ms < 10 ? 1 : 0;
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(ms)} ms`;
}

/** Duration as m:ss or h:mm:ss. */
export function formatDuration(ms: number): string {
  const total = Math.round(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

const LOCAL_TIME = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})/;

/**
 * Formats a capture time exactly as recorded (local wall-clock time of the
 * camera); it is never converted to the viewer's time zone.
 */
export function formatCapture(
  locale: Locale,
  local: string,
  style: 'short' | 'medium' | 'long' = 'long',
): string {
  const m = LOCAL_TIME.exec(local);
  if (!m) return local;
  const [, y, mo, d, h, mi, s] = m.map(Number) as [number, number, number, number, number, number, number];
  const date = new Date(Date.UTC(y, mo - 1, d, h, mi, s));
  const options: Intl.DateTimeFormatOptions =
    style === 'short'
      ? { dateStyle: 'medium', timeZone: 'UTC' }
      : style === 'medium'
        ? { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' }
        : { dateStyle: 'long', timeStyle: 'medium', timeZone: 'UTC' };
  return new Intl.DateTimeFormat(locale, options).format(date);
}

/** Formats an RFC 3339 timestamp in the viewer's time zone. */
export function formatTimestamp(locale: Locale, value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(date);
}

export function formatCoordinate(locale: Locale, lat: number, lon: number): string {
  const f = new Intl.NumberFormat(locale, { minimumFractionDigits: 5, maximumFractionDigits: 5 });
  return `${f.format(lat)}, ${f.format(lon)}`;
}
