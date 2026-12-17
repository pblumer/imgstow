// Per-browser view settings. Stored values are validated field by field; an
// invalid or outdated value falls back to its default instead of breaking the UI.
import { isLocale } from './i18n';
import type { Locale } from './messages';

export type Theme = 'system' | 'light' | 'dark';

export interface Settings {
  theme: Theme;
  /** null = follow the browser language. */
  locale: Locale | null;
  thumbSize: number;
  detailsOpen: boolean;
  /** Folder view shows media of subfolders too. */
  includeSubfolders: boolean;
}

export const THUMB_MIN = 96;
export const THUMB_MAX = 320;
export const STORAGE_KEY = 'imgstow.settings.v1';

export const DEFAULTS: Settings = {
  theme: 'system',
  locale: null,
  thumbSize: 168,
  detailsOpen: true,
  includeSubfolders: false,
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
  return { theme, locale, thumbSize: thumb, detailsOpen, includeSubfolders };
}
