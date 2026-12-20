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
    case 'paused':
      return 'stopped';
  }
}

/**
 * True when a scan can be resumed: it is paused or was interrupted, and no
 * newer scan of the same folder exists (`jobs` is newest first).
 */
export function canResume(job: Job, jobs: readonly Job[]): boolean {
  if (job.kind !== 'scan' || (job.status !== 'paused' && job.status !== 'interrupted')) return false;
  const latest = jobs.find((j) => j.kind === 'scan' && j.storage_root_id === job.storage_root_id);
  return latest?.id === job.id;
}

/** Patterns from a text field: one per line, blank lines dropped. */
export function parsePatterns(text: string): string[] {
  return text
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line !== '');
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

/** Units per video in a video export's counters (thousandths of videos). */
export const VIDEO_PROGRESS_UNITS = 1000;

/** A video export's progress: the video being converted, the number of videos and the percent done. */
export function videoProgress(job: Pick<Job, 'processed' | 'discovered'>): {
  current: number;
  total: number;
  percent: number;
} {
  const total = Math.max(1, Math.round(job.discovered / VIDEO_PROGRESS_UNITS));
  const current = Math.min(total, Math.floor(job.processed / VIDEO_PROGRESS_UNITS) + 1);
  const percent = Math.min(100, Math.floor((job.processed / Math.max(1, job.discovered)) * 100));
  return { current, total, percent };
}
