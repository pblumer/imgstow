import { describe, expect, it } from 'vitest';
import { DEFAULTS, THUMB_MAX, parseSettings } from './settings';

describe('parseSettings', () => {
  it('falls back to defaults for missing or broken data', () => {
    expect(parseSettings(null)).toEqual(DEFAULTS);
    expect(parseSettings('{not json')).toEqual(DEFAULTS);
    expect(parseSettings('[]')).toEqual(DEFAULTS);
  });

  it('keeps valid fields and repairs invalid ones', () => {
    const s = parseSettings(JSON.stringify({ theme: 'dark', locale: 'xx', thumbSize: 9999, detailsOpen: 'yes' }));
    expect(s).toEqual({ ...DEFAULTS, theme: 'dark', thumbSize: THUMB_MAX });
    expect(parseSettings(JSON.stringify({ locale: 'de-CH' })).locale).toBe('de-CH');
    const view = parseSettings(JSON.stringify({ groupBy: 'day', order: 'oldest' }));
    expect([view.groupBy, view.order]).toEqual(['day', 'oldest']);
    const bad = parseSettings(JSON.stringify({ groupBy: 'week', order: 'random' }));
    expect([bad.groupBy, bad.order]).toEqual([DEFAULTS.groupBy, DEFAULTS.order]);
    // 'manual' is only an album order; outside albums it falls back.
    const manual = parseSettings(JSON.stringify({ order: 'manual', albumOrder: 'capture' }));
    expect([manual.order, manual.albumOrder]).toEqual([DEFAULTS.order, 'capture']);
    expect(parseSettings(JSON.stringify({ albumOrder: 'x' })).albumOrder).toBe('manual');
    expect(parseSettings(JSON.stringify({ viewMode: 'list' })).viewMode).toBe('list');
    expect(parseSettings(JSON.stringify({ viewMode: 'table' })).viewMode).toBe('grid');
  });
});
