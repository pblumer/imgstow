import { describe, expect, it } from 'vitest';
import { dayStarts, locate, sectionLabel, sections } from './timeline';

const days = [
  { day: '2024-03-02', count: 3 },
  { day: '2024-03-01', count: 2 },
  { day: '2024-02-28', count: 4 },
  { day: '2023-12-31', count: 1 },
];

describe('sections', () => {
  it('groups consecutive days by year, month or day', () => {
    expect(sections(days, 'month')).toEqual([
      { key: '2024-03', start: 0, count: 5 },
      { key: '2024-02', start: 5, count: 4 },
      { key: '2023-12', start: 9, count: 1 },
    ]);
    expect(sections(days, 'year').map((s) => [s.key, s.count])).toEqual([
      ['2024', 9],
      ['2023', 1],
    ]);
    expect(sections(days, 'day')).toHaveLength(4);
    expect(sections(days, 'none')).toEqual([{ key: '', start: 0, count: 10 }]);
    expect(sections([], 'month')).toEqual([]);
  });
});

describe('locate', () => {
  it('turns an item index into day and offset', () => {
    const starts = dayStarts(days);
    expect(starts).toEqual([0, 3, 5, 9]);
    expect(locate(days, starts, 0)).toEqual({ day: '2024-03-02', offset: 0 });
    expect(locate(days, starts, 4)).toEqual({ day: '2024-03-01', offset: 1 });
    expect(locate(days, starts, 9)).toEqual({ day: '2023-12-31', offset: 0 });
    expect(locate(days, starts, 10)).toBeNull();
    expect(locate(days, starts, -1)).toBeNull();
    expect(locate([], [], 0)).toBeNull();
  });
});

describe('sectionLabel', () => {
  it('formats keys without shifting the date', () => {
    expect(sectionLabel('en', '2024', 'year')).toBe('2024');
    expect(sectionLabel('en', '2024-03', 'month')).toBe('March 2024');
    expect(sectionLabel('de-CH', '2024-03', 'month')).toBe('März 2024');
    expect(sectionLabel('en', '2024-03-01', 'day')).toBe('Friday, March 1, 2024');
  });
});
