import { describe, expect, it } from 'vitest';
import type { Job } from './api-types';
import { canResume, formatJobDuration, jobDuration, jobOutcome, parsePatterns, videoProgress } from './jobs';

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
    expect(jobOutcome({ status: 'paused' })).toBe('stopped');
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

describe('scan control helpers', () => {
  const job = (id: string, status: Job['status'], root = 'r1', kind: Job['kind'] = 'scan') =>
    ({ id, status, kind, storage_root_id: root }) as Job;

  it('resumes only the newest paused or interrupted scan of a folder', () => {
    const paused = job('a', 'paused');
    expect(canResume(paused, [paused])).toBe(true);
    expect(canResume(job('b', 'interrupted'), [job('b', 'interrupted')])).toBe(true);
    // A newer scan of the same folder replaced it; other folders do not matter.
    expect(canResume(paused, [job('n', 'succeeded'), paused])).toBe(false);
    expect(canResume(paused, [job('o', 'running', 'r2'), paused])).toBe(true);
    expect(canResume(job('c', 'cancelled'), [job('c', 'cancelled')])).toBe(false);
    expect(canResume(job('i', 'interrupted', 'r1', 'import'), [job('i', 'interrupted', 'r1', 'import')])).toBe(false);
  });

  it('reads one pattern per line', () => {
    expect(parsePatterns('  *.jpg \n\n**/tmp/**\r\n')).toEqual(['*.jpg', '**/tmp/**']);
    expect(parsePatterns('')).toEqual([]);
  });
});

describe('videoProgress', () => {
  it('counts videos and the percent from thousandths', () => {
    expect(videoProgress({ processed: 0, discovered: 3000 })).toEqual({ current: 1, total: 3, percent: 0 });
    expect(videoProgress({ processed: 1500, discovered: 3000 })).toEqual({ current: 2, total: 3, percent: 50 });
    expect(videoProgress({ processed: 3000, discovered: 3000 })).toEqual({ current: 3, total: 3, percent: 100 });
    expect(videoProgress({ processed: 0, discovered: 0 })).toEqual({ current: 1, total: 1, percent: 0 });
  });
});
