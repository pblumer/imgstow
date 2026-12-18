<script lang="ts">
  import type { Job, JobItemIssue } from '../lib/api-types';
  import { formatTimestamp } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  /** Issues shown at most; the job's counters tell how many there are. */
  const SHOWN = 500;

  let dialog: Dialog;
  let job = $state<Job | null>(null);
  let issues = $state<JobItemIssue[] | null>(null);
  const total = $derived(job ? job.error_count + job.warning_count : 0);

  export async function open(target: Job) {
    job = target;
    issues = null;
    dialog.open();
    try {
      const loaded = await app.issues(target.id, SHOWN);
      if (job?.id === target.id) issues = loaded;
    } catch (err) {
      app.error = app.describeError(err);
      issues = [];
    }
  }
</script>

<Dialog bind:this={dialog} title={!job || job.kind === 'scan'
    ? app.t('issues.title', { folder: app.folderName(job?.storage_root_id) })
    : app.t('issues.titleJob', { kind: app.t(`history.kind.${job.kind}`) })}>
  {#if job}
    <p class="meta">{app.t('issues.started', { time: formatTimestamp(app.locale, job.created_at) })}</p>
  {/if}
  {#if issues === null}
    <p>{app.t('common.loading')}</p>
  {:else if issues.length === 0}
    <p>{app.t('issues.none')}</p>
  {:else}
    {#if total > issues.length}
      <p class="meta">{app.t('issues.truncated', { shown: issues.length, total })}</p>
    {/if}
    <ul>
      {#each issues as issue, i (i)}
        <li class={issue.severity}>
          <Icon name="warning" size={16} />
          <div>
            <strong>{app.t(issue.severity === 'error' ? 'issues.error' : 'issues.warning')}</strong>
            <code>{issue.item}</code>
            <span>{issue.message}</span>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</Dialog>

<style>
  .meta {
    margin: 0;
    color: var(--muted);
    font-size: 12.5px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-3);
  }
  li {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  li > :global(svg) {
    flex-shrink: 0;
    margin-top: 2px;
  }
  li.error {
    color: var(--danger);
  }
  li.warning {
    color: var(--warning);
  }
  li div {
    display: grid;
    color: var(--text);
  }
  code {
    font-family: var(--mono);
    font-size: 12px;
    word-break: break-all;
  }
</style>
