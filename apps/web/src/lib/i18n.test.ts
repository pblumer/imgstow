import { describe, expect, it } from 'vitest';
import { detectLocale, localizedError, translate, translatePlural } from './i18n';
import { catalogs, en } from './messages';

describe('i18n', () => {
  it('has every key in every locale, without empty texts', () => {
    const keys = Object.keys(en).sort();
    for (const [locale, messages] of Object.entries(catalogs)) {
      expect(Object.keys(messages).sort(), locale).toEqual(keys);
      for (const [key, text] of Object.entries(messages)) expect(text.trim(), `${locale} ${key}`).not.toBe('');
    }
  });

  it('keeps the same placeholders in translations', () => {
    const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    for (const [key, text] of Object.entries(en)) {
      expect(placeholders(catalogs['de-CH'][key as keyof typeof en]), key).toEqual(placeholders(text));
    }
  });

  it('uses Swiss spelling (no sharp s)', () => {
    for (const text of Object.values(catalogs['de-CH'])) expect(text).not.toContain('ß');
  });

  it('detects the locale from browser preferences', () => {
    expect(detectLocale(['de-DE', 'en'])).toBe('de-CH');
    expect(detectLocale(['fr-CH', 'en-GB'])).toBe('en');
    expect(detectLocale([])).toBe('en');
  });

  it('formats numbers per locale and picks plural forms', () => {
    expect(translatePlural('en', 'status.count', 1)).toBe('1 item');
    expect(translatePlural('en', 'status.count', 12450)).toBe('12,450 items');
    expect(translatePlural('de-CH', 'status.count', 12450)).toMatch(/^12['’]450 Medien$/); // the ICU version decides the apostrophe
    expect(translate('en', 'sidebar.rescan', { folder: 'Holiday' })).toBe('Scan Holiday again');
  });

  it('puts server errors into the language of the interface', () => {
    expect(localizedError('en', 'conflict', 'the folder is already in the library')).toBe(
      'the folder is already in the library',
    );
    expect(localizedError('de-CH', 'conflict', 'the folder is already in the library')).toBe(
      'Das widerspricht dem aktuellen Stand. Meldung des Servers (englisch): the folder is already in the library',
    );
    expect(localizedError('de-CH', 'internal', 'internal error')).toBe('Im imgstow-Dienst ist etwas schiefgegangen.');
    expect(localizedError('de-CH', 'too_many_requests', 'try again shortly')).toBe(
      'Zu viele Anfragen von deiner Adresse. Warte einen Moment und versuche es nochmals. Meldung des Servers (englisch): try again shortly',
    );
    expect(localizedError('de-CH', 'something_new', 'detail')).toBe('detail');
  });
});
