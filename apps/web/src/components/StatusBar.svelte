<script lang="ts">
  import { isActive } from '../lib/api';
  import type { Job } from '../lib/api-types';
  import { canResume, videoProgress } from '../lib/jobs';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let { onIssues, onHistory }: { onIssues: (job: Job) => void; onHistory: () => void } = $props();

  const job = $derived<Job | undefined>(app.activeJobs[0] ?? app.jobs[0]);

  function describe(job: Job): string {
    const folder = app.folderName(job.storage_root_id);
    if (job.kind === 'export') return describeExport(job);
    if (job.kind === 'photo_export') return describePhotoExport(job);
    if (job.kind === 'video_export') return describeVideoExport(job);
    if (job.kind === 'apply_export') return describeApply(job);
    if (job.kind === 'apply_preset') return describeApplyPreset(job);
    if (job.kind === 'integrity') return describeIntegrity(job);
    if (job.kind === 'transfer') return describeTransfer(job, folder);
    if (job.kind === 'offline_sync') return describeOffline(job);
    if (job.kind !== 'scan') return describeImport(job, folder);
    switch (job.status) {
      case 'running':
        return app.t('status.running', { folder, processed: job.processed, discovered: job.discovered });
      case 'queued':
        return app.t('status.queued', { folder });
      case 'succeeded':
        return app.t('status.succeeded', { folder, added: job.added, updated: job.updated, missing: job.missing });
      case 'completed_with_errors':
        return app.t('status.completed_with_errors', { folder, errors: job.error_count });
      case 'failed':
        return app.t('status.failed', { folder, message: job.message ?? '' });
      case 'cancelled':
        return app.t('status.cancelled', { folder });
      case 'interrupted':
        return app.t('status.interrupted', { folder });
      case 'paused':
        return app.t('status.paused', { folder, processed: job.added + job.updated + job.unchanged });
    }
  }

  function describeExport(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.export.running', { processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      return app.tp('status.export.done', job.processed);
    }
    return app.t(`job.${job.status}`);
  }

  function describePhotoExport(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.photoExport.running', { processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      return app.tp('status.photoExport.done', job.added);
    }
    return job.message ?? app.t(`job.${job.status}`);
  }

  function describeVideoExport(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.videoExport.running', videoProgress(job));
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      return app.tp('status.videoExport.done', job.added);
    }
    return job.message ?? app.t(`job.${job.status}`);
  }

  function describeApplyPreset(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.applyPreset.running', { processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      return app.tp('status.applyPreset.done', job.updated + job.unchanged);
    }
    return job.message ?? app.t(`job.${job.status}`);
  }

  function describeIntegrity(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.integrity.running', { processed: job.processed });
    }
    if (job.status === 'succeeded') return app.t('status.integrity.clean');
    if (job.status === 'completed_with_errors') {
      return app.tp('status.integrity.found', job.error_count + job.warning_count);
    }
    return job.message ?? app.t(`job.${job.status}`);
  }

  function describeApply(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.applyExport.running', { processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') return app.t('status.applyExport.done');
    return job.message ?? app.t(`job.${job.status}`);
  }

  function describeOffline(job: Job): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.offline.running', { processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      return app.t('status.offline.done', { added: job.added });
    }
    return job.message ?? app.t(`job.${job.status}`);
  }

  function describeTransfer(job: Job, folder: string): string {
    if (job.status === 'running' || job.status === 'queued') {
      return app.t('status.transfer.running', { folder, processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      const done = app.t('status.transfer.done', { folder, added: job.added });
      return job.error_count > 0 ? `${done} · ${app.t('status.showIssues', { count: job.error_count })}` : done;
    }
    return job.message ?? app.t(`job.${job.status}`);
  }

  /** Plan and copy jobs of an import; outcomes other than success use the job texts. */
  function describeImport(job: Job, folder: string): string {
    const plan = job.kind === 'import_plan';
    if (job.status === 'running' || job.status === 'queued') {
      return plan
        ? app.t('status.import_plan.running', { processed: job.processed, discovered: job.discovered })
        : app.t('status.import.running', { folder, processed: job.processed, discovered: job.discovered });
    }
    if (job.status === 'succeeded' || job.status === 'completed_with_errors') {
      const done = plan
        ? app.t('status.import_plan.done')
        : app.t('status.import.done', { folder, added: job.added, unchanged: job.unchanged });
      return job.error_count > 0 ? `${done} · ${app.t('status.showIssues', { count: job.error_count })}` : done;
    }
    return job.message ?? app.t(`job.${job.status}`);
  }
</script>

<footer class="status">
  <span class="count">{app.tp('status.count', app.total)}</span>
  <div class="spacer"></div>
  {#if job}
    <div class="job" role="status" aria-live="polite" aria-label={app.t('status.jobs')}>
      {#if isActive(job)}
        <progress
          max={Math.max(1, job.discovered)}
          value={job.processed}
          aria-label={describe(job)}
        ></progress>
      {/if}
      <span class:problem={job.status === 'failed' || job.status === 'completed_with_errors'}>{describe(job)}</span>
      {#if job.error_count + job.warning_count > 0}
        <button class="button quiet small" type="button" onclick={() => onIssues(job)}>
          {app.t('status.showIssues', { count: job.error_count + job.warning_count })}
        </button>
      {/if}
      {#if isActive(job) && job.kind === 'scan'}
        <button class="button quiet small" type="button" disabled={app.cancelling.has(job.id)} onclick={() => void app.pause(job.id)}>
          {app.t('status.pause')}
        </button>
      {/if}
      {#if canResume(job, app.jobs)}
        <button class="button small" type="button" onclick={() => void app.resume(job.id)}>{app.t('status.resume')}</button>
      {/if}
      {#if isActive(job)}
        <button class="button small" type="button" disabled={app.cancelling.has(job.id)} onclick={() => void app.cancel(job.id)}>
          {app.cancelling.has(job.id)
            ? app.t('status.cancelling')
            : job.kind === 'scan'
              ? app.t('status.cancel')
              : job.kind === 'export' || job.kind === 'photo_export' || job.kind === 'video_export'
                ? app.t('status.export.cancel')
                : job.kind === 'apply_preset'
                  ? app.t('common.cancel')
                : job.kind === 'integrity'
                  ? app.t('status.integrity.cancel')
                  : job.kind === 'transfer'
                    ? app.t('status.transfer.cancel')
                    : job.kind === 'offline_sync'
                      ? app.t('status.offline.cancel')
                    : app.t('status.import.cancel')}
        </button>
      {/if}
    </div>
    <button class="icon-button small-icon" type="button" onclick={onHistory} aria-label={app.t('status.history')} title={app.t('status.history')}>
      <Icon name="history" size={16} />
    </button>
  {/if}
</footer>

<style>
  .status {
    height: var(--status-height);
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 0 var(--space-4);
    border-top: 1px solid var(--border);
    background: var(--surface);
    color: var(--muted);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
  }
  .spacer {
    flex: 1;
  }
  .job {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .job span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .problem {
    color: var(--danger);
  }
  progress {
    width: 120px;
    accent-color: var(--accent);
  }
  .small-icon {
    width: 26px;
    height: 26px;
  }
  .small {
    min-height: 24px;
    padding: 0 var(--space-2);
    font-size: 12.5px;
  }
  /* Touch screens (UX-08): a taller bar with targets of 40px. */
  @media (pointer: coarse) {
    .status {
      height: auto;
      min-height: 44px;
      padding: 2px var(--space-2) 2px var(--space-3);
      gap: var(--space-2);
    }
    .small-icon {
      flex: none;
      width: 40px;
      height: 40px;
    }
    .small {
      min-height: 40px;
    }
  }
</style>
