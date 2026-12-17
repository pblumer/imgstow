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
    expect(s).toEqual({ theme: 'dark', locale: null, thumbSize: THUMB_MAX, detailsOpen: true });
    expect(parseSettings(JSON.stringify({ locale: 'de-CH' })).locale).toBe('de-CH');
  });
});
