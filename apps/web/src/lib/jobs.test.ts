import { describe, expect, it } from 'vitest';
import { formatJobDuration, jobDuration, jobOutcome } from './jobs';

describe('job history helpers', () => {
  it('measures finished and running jobs', () => {
    const created_at = '2026-12-17T10:00:00Z';
    expect(jobDuration({ created_at, finished_at: '2026-12-17T10:01:30.5Z' }, 0)).toBe(90_500);
    expect(jobDuration({ created_at, finished_at: null }, Date.parse('2026-12-17T10:00:05Z'))).toBe(5_000);
    // Clock skew never yields negative durations; garbage yields none.
    expect(jobDuration({ created_at, finished_at: '2026-12-17T09:59:00Z' }, 0)).toBe(0);
    expect(jobDuration({ created_at: 'x', finished_at: null }, 0)).toBeNull();
  });

  it('maps every status to an outcome', () => {
    expect(jobOutcome({ status: 'running' })).toBe('active');
    expect(jobOutcome({ status: 'queued' })).toBe('active');
    expect(jobOutcome({ status: 'succeeded' })).toBe('ok');
    expect(jobOutcome({ status: 'completed_with_errors' })).toBe('problem');
    expect(jobOutcome({ status: 'failed' })).toBe('problem');
    expect(jobOutcome({ status: 'cancelled' })).toBe('stopped');
    expect(jobOutcome({ status: 'interrupted' })).toBe('stopped');
  });

  it('formats short and long durations', () => {
    expect(formatJobDuration('en', 40)).toBe('< 0.1 s');
    expect(formatJobDuration('en', 230)).toBe('0.2 s');
    expect(formatJobDuration('de-CH', 4_250)).toBe('4.3 s');
    expect(formatJobDuration('en', 42_400)).toBe('42 s');
    expect(formatJobDuration('en', 125_000)).toBe('2:05');
  });
});
