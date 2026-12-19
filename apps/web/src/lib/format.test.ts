import { describe, expect, it } from 'vitest';
import { formatBytes, formatCapture, formatCoordinate, formatDuration, formatMs } from './format';

describe('format', () => {
  it('formats sizes', () => {
    expect(formatBytes('en', 0)).toBe('0 B');
    expect(formatBytes('en', 1536)).toBe('1.5 KB');
    expect(formatBytes('en', 5 * 1024 * 1024)).toBe('5 MB');
    expect(formatBytes('de-CH', 1536)).toBe('1.5 KB');
  });

  it('formats durations', () => {
    expect(formatDuration(5_400)).toBe('0:05');
    expect(formatDuration(65_000)).toBe('1:05');
    expect(formatDuration(3_725_000)).toBe('1:02:05');
  });

  it('keeps the recorded wall-clock time', () => {
    // 23:30 local must not move to another day in any viewer time zone.
    const text = formatCapture('en', '2024-03-31T23:30:00', 'long');
    expect(text).toContain('March 31, 2024');
    expect(text).toContain('11:30:00');
    // The list view: date and time, without seconds.
    const medium = formatCapture('en', '2024-03-31T23:30:00', 'medium');
    expect(medium).toContain('Mar 31, 2024');
    expect(medium).toContain('11:30');
    expect(medium).not.toContain(':00 ');
    expect(formatCapture('en', 'garbage')).toBe('garbage');
  });

  it('formats coordinates', () => {
    expect(formatCoordinate('en', 47.3769, 8.5417)).toBe('47.37690, 8.54170');
  });
});

describe('formatMs', () => {
  it('keeps one decimal only for short times', () => {
    expect(formatMs('en', 2.345)).toBe('2.3 ms');
    expect(formatMs('en', 42.6)).toBe('43 ms');
    expect(formatMs('en', 1234)).toBe('1,234 ms');
  });
});
