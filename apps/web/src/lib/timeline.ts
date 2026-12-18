// Timeline shape: groups (sections) from the day counts of the server, and the
// random-access position (day + offset) of any item index. Pure functions.
import type { DayCount } from './api-types';
import type { Locale } from './messages';

export type GroupBy = 'year' | 'month' | 'day' | 'none';
export const GROUP_BY: readonly GroupBy[] = ['year', 'month', 'day', 'none'];

export interface Section {
  /** `YYYY`, `YYYY-MM`, `YYYY-MM-DD` or '' without grouping. */
  key: string;
  /** Index of the first item. */
  start: number;
  count: number;
}

function keyOf(day: string, groupBy: GroupBy): string {
  switch (groupBy) {
    case 'year':
      return day.slice(0, 4);
    case 'month':
      return day.slice(0, 7);
    case 'day':
      return day;
    case 'none':
      return '';
  }
}

/** Consecutive days with the same key form one section (days are in timeline order). */
export function sections(days: readonly DayCount[], groupBy: GroupBy): Section[] {
  const out: Section[] = [];
  let start = 0;
  for (const d of days) {
    const key = keyOf(d.day, groupBy);
    const last = out[out.length - 1];
    if (last && last.key === key) last.count += d.count;
    else out.push({ key, start, count: d.count });
    start += d.count;
  }
  return out;
}

/** First item index of every day (same order as `days`). */
export function dayStarts(days: readonly DayCount[]): number[] {
  const starts: number[] = [];
  let start = 0;
  for (const d of days) {
    starts.push(start);
    start += d.count;
  }
  return starts;
}

/** Day and offset in that day for an item index, for `?day=&offset=`. */
export function locate(
  days: readonly DayCount[],
  starts: readonly number[],
  index: number,
): { day: string; offset: number } | null {
  if (days.length === 0 || index < 0) return null;
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid]! <= index) lo = mid;
    else hi = mid - 1;
  }
  const day = days[lo]!;
  const offset = index - starts[lo]!;
  return offset < day.count ? { day: day.day, offset } : null;
}

/** Heading of a section in the viewer's language; dates as recorded (no time zone shift). */
export function sectionLabel(locale: Locale, key: string, groupBy: GroupBy): string {
  const [y, m, d] = key.split('-').map(Number);
  if (!y) return key;
  const date = new Date(Date.UTC(y, (m ?? 1) - 1, d ?? 1));
  const options: Intl.DateTimeFormatOptions =
    groupBy === 'year'
      ? { year: 'numeric', timeZone: 'UTC' }
      : groupBy === 'month'
        ? { year: 'numeric', month: 'long', timeZone: 'UTC' }
        : { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric', timeZone: 'UTC' };
  return new Intl.DateTimeFormat(locale, options).format(date);
}
