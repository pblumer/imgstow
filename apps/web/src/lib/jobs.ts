// Pure helpers for the job history (testable without the DOM).
import type { Job } from './api-types';
import { formatDuration } from './format';
import type { Locale } from './messages';

/** Milliseconds a job ran; running jobs are measured up to `now`. */
export function jobDuration(job: Pick<Job, 'created_at' | 'finished_at'>, now: number): number | null {
  const start = Date.parse(job.created_at);
  const end = job.finished_at ? Date.parse(job.finished_at) : now;
  if (Number.isNaN(start) || Number.isNaN(end)) return null;
  return Math.max(0, end - start);
}

export type Outcome = 'active' | 'ok' | 'problem' | 'stopped';

/** Coarse outcome for the history list (colour and icon). */
export function jobOutcome(job: Pick<Job, 'status'>): Outcome {
  switch (job.status) {
    case 'queued':
    case 'running':
      return 'active';
    case 'succeeded':
      return 'ok';
    case 'completed_with_errors':
    case 'failed':
      return 'problem';
    case 'cancelled':
    case 'interrupted':
      return 'stopped';
  }
}

/**
 * Job duration for the history: seconds with one decimal below ten seconds
 * (scans are often that fast), whole seconds below a minute, then m:ss.
 */
export function formatJobDuration(locale: Locale, ms: number): string {
  if (ms < 100) {
    return `< ${new Intl.NumberFormat(locale, { minimumFractionDigits: 1 }).format(0.1)} s`;
  }
  if (ms < 60_000) {
    const seconds = ms / 1000;
    const digits = seconds < 10 ? 1 : 0;
    return `${new Intl.NumberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(seconds)} s`;
  }
  return formatDuration(ms);
}
