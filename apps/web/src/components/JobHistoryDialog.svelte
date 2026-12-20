<script lang="ts">
  import { isActive } from '../lib/api';
  import type { Job } from '../lib/api-types';
  import { formatTimestamp } from '../lib/format';
  import { formatJobDuration, jobDuration, jobOutcome, videoProgress } from '../lib/jobs';
  import type { MessageKey } from '../lib/messages';
  import { HISTORY_JOBS, app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  let { onIssues }: { onIssues: (job: Job) => void } = $props();

  let dialog: Dialog;
  let loading = $state(false);
  /** Ticks once a second while a job runs, for its growing duration. */
  let now = $state(Date.now());

  $effect(() => {
    if (!app.jobs.some(isActive)) return;
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  export async function open() {
    loading = true;
    now = Date.now();
    dialog.open();
    await app.loadJobHistory();
    loading = false;
  }

  function folder(job: Job): string {
    const name = app.folderName(job.storage_root_id) || app.t('history.removedFolder');
    return job.kind === 'scan' ? name : `${app.t(`history.kind.${job.kind}`)} · ${name}`;
  }

  function duration(job: Job): string {
    const ms = jobDuration(job, now);
    return ms === null ? '–' : formatJobDuration(app.locale, ms);
  }
</script>

<Dialog bind:this={dialog} title={app.t('history.title')} wide>
  {#if loading && app.jobs.length === 0}
    <p>{app.t('common.loading')}</p>
  {:else if app.jobs.length === 0}
    <p>{app.t('history.empty')}</p>
  {:else}
    <p class="meta">{app.t('history.limit', { count: HISTORY_JOBS })}</p>
    <table>
      <thead>
        <tr>
          <th scope="col">{app.t('history.folder')}</th>
          <th scope="col">{app.t('history.started')}</th>
          <th scope="col" class="num">{app.t('history.duration')}</th>
          <th scope="col">{app.t('history.result')}</th>
        </tr>
      </thead>
      <tbody>
        {#each app.jobs as job (job.id)}
          {@const outcome = jobOutcome(job)}
          {@const problems = job.error_count + job.warning_count}
          <tr>
            <td class="folder" title={folder(job)}>{folder(job)}</td>
            <td class="when">{formatTimestamp(app.locale, job.created_at)}</td>
            <td class="num">{duration(job)}</td>
            <td>
              <div class="result {outcome}">
                <strong>{app.t(`job.${job.status}` as MessageKey)}</strong>
                {#if isActive(job)}
                  <progress max={Math.max(1, job.discovered)} value={job.processed}></progress>
                {/if}
              </div>
              <div class="detail">
                {app.t('history.files', { count: job.kind === 'video_export' ? videoProgress(job).total : job.discovered })} ·
                {app.t('history.counts', {
                  added: job.added,
                  updated: job.updated,
                  unchanged: job.unchanged,
                  missing: job.missing,
                })}
              </div>
              {#if job.message}
                <div class="detail message">{job.message}</div>
              {/if}
              {#if problems > 0}
                <button class="button quiet small" type="button" onclick={() => onIssues(job)}>
                  <Icon name="warning" size={14} />
                  {app.t('history.problems', { errors: job.error_count, warnings: job.warning_count })}
                </button>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</Dialog>

<style>
  .meta {
    margin: 0;
    color: var(--muted);
    font-size: 12.5px;
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  th {
    text-align: left;
    font-weight: 600;
    color: var(--muted);
    font-size: 12px;
    padding: 0 var(--space-3) var(--space-2) 0;
    border-bottom: 1px solid var(--border);
  }
  td {
    vertical-align: top;
    padding: var(--space-3) var(--space-3) var(--space-3) 0;
    border-bottom: 1px solid var(--border);
  }
  .num {
    text-align: right;
    white-space: nowrap;
  }
  .folder {
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .when {
    white-space: nowrap;
    color: var(--muted);
  }
  .result {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .result.problem strong {
    color: var(--danger);
  }
  .result.stopped strong {
    color: var(--warning);
  }
  .result.active strong {
    color: var(--accent);
  }
  .detail {
    color: var(--muted);
    font-size: 12px;
    margin-top: 2px;
  }
  .message {
    word-break: break-word;
  }
  progress {
    width: 100px;
    accent-color: var(--accent);
  }
  .small {
    margin-top: var(--space-1);
    min-height: 24px;
    padding: 0 var(--space-2);
    font-size: 12px;
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
</style>
