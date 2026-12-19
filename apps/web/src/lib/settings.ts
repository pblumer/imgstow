// Per-browser view settings. Stored values are validated field by field; an
// invalid or outdated value falls back to its default instead of breaking the UI.
import type { TimelineOrder } from './api-types';
import { isLocale } from './i18n';
import type { Locale } from './messages';
import { GROUP_BY, type GroupBy } from './timeline';

export type Theme = 'system' | 'light' | 'dark';

export interface Settings {
  theme: Theme;
  /** null = follow the browser language. */
  locale: Locale | null;
  thumbSize: number;
  detailsOpen: boolean;
  /** Folder view shows media of subfolders too. */
  includeSubfolders: boolean;
  /** Timeline sections. */
  groupBy: GroupBy;
  /** Order outside albums (by capture time). */
  order: CaptureOrder;
  /** Order in albums: the album's own (manual) order or by capture time. */
  albumOrder: AlbumOrder;
  /** Thumbnails in a grid, or one medium per row with its details. */
  viewMode: ViewMode;
}

export type ViewMode = 'grid' | 'list';

export type CaptureOrder = Exclude<TimelineOrder, 'manual'>;
export type AlbumOrder = 'manual' | 'capture';

export const THUMB_MIN = 96;
export const THUMB_MAX = 320;
export const STORAGE_KEY = 'imgstow.settings.v1';

export const DEFAULTS: Settings = {
  theme: 'system',
  locale: null,
  thumbSize: 168,
  detailsOpen: true,
  includeSubfolders: false,
  groupBy: 'month',
  order: 'newest',
  albumOrder: 'manual',
  viewMode: 'grid',
};

export function parseSettings(raw: string | null): Settings {
  let value: unknown;
  try {
    value = raw ? JSON.parse(raw) : null;
  } catch {
    value = null;
  }
  const v = (typeof value === 'object' && value !== null ? value : {}) as Record<string, unknown>;
  const theme = v.theme === 'light' || v.theme === 'dark' || v.theme === 'system' ? v.theme : DEFAULTS.theme;
  const locale = isLocale(v.locale) ? v.locale : null;
  const thumb =
    typeof v.thumbSize === 'number' && Number.isFinite(v.thumbSize)
      ? Math.min(THUMB_MAX, Math.max(THUMB_MIN, Math.round(v.thumbSize)))
      : DEFAULTS.thumbSize;
  const detailsOpen = typeof v.detailsOpen === 'boolean' ? v.detailsOpen : DEFAULTS.detailsOpen;
  const includeSubfolders =
    typeof v.includeSubfolders === 'boolean' ? v.includeSubfolders : DEFAULTS.includeSubfolders;
  const groupBy = GROUP_BY.includes(v.groupBy as GroupBy) ? (v.groupBy as GroupBy) : DEFAULTS.groupBy;
  const order = v.order === 'newest' || v.order === 'oldest' ? v.order : DEFAULTS.order;
  const albumOrder = v.albumOrder === 'manual' || v.albumOrder === 'capture' ? v.albumOrder : DEFAULTS.albumOrder;
  const viewMode = v.viewMode === 'grid' || v.viewMode === 'list' ? v.viewMode : DEFAULTS.viewMode;
  return { theme, locale, thumbSize: thumb, detailsOpen, includeSubfolders, groupBy, order, albumOrder, viewMode };
}
