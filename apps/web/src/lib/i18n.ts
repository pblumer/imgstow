import { catalogs, LOCALES, type Locale, type MessageKey } from './messages';

export type Params = Record<string, string | number>;

/** Picks the best supported locale for the browser's preferred languages. */
export function detectLocale(preferred: readonly string[]): Locale {
  for (const tag of preferred) {
    const lower = tag.toLowerCase();
    if (lower.startsWith('de')) return 'de-CH';
    if (lower.startsWith('en')) return 'en';
  }
  return 'en';
}

export function isLocale(value: unknown): value is Locale {
  return typeof value === 'string' && (LOCALES as readonly string[]).includes(value);
}

function interpolate(template: string, locale: Locale, params: Params): string {
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    if (value === undefined) return match;
    return typeof value === 'number' ? new Intl.NumberFormat(locale).format(value) : value;
  });
}

export function translate(locale: Locale, key: MessageKey, params: Params = {}): string {
  const template = catalogs[locale][key] ?? catalogs.en[key];
  return interpolate(template, locale, params);
}

type PluralBase<K> = K extends `${infer B}_one` ? B : never;
export type PluralKey = PluralBase<MessageKey>;

/** Plural-aware lookup: uses `<key>_one` / `<key>_other`. */
export function translatePlural(locale: Locale, key: PluralKey, count: number, params: Params = {}): string {
  const category = new Intl.PluralRules(locale).select(count) === 'one' ? 'one' : 'other';
  return translate(locale, `${key}_${category}` as MessageKey, { count, ...params });
}

const ERROR_CODES = [
  'not_found',
  'invalid_input',
  'forbidden',
  'conflict',
  'unavailable',
  'unsupported',
  'quota_exceeded',
  'unauthenticated',
  'too_many_requests',
  'internal',
] as const;

/** A server error in the interface's language. The server's messages are
 * English and precise; in English they are shown as they are. In other
 * languages a translated sentence for the error's code comes first, and the
 * server's message follows, marked as English, so that nothing is lost. */
export function localizedError(locale: Locale, code: string, message: string): string {
  if (locale === 'en') return message;
  const known = (ERROR_CODES as readonly string[]).includes(code);
  if (!known) return message;
  const lead = translate(locale, `error.${code}` as MessageKey);
  if (code === 'internal') return lead;
  return translate(locale, 'error.withDetail', { lead, detail: message });
}
