<script lang="ts">
  import type { JobItemIssue } from '../lib/api-types';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  let dialog: Dialog;
  let issues = $state<JobItemIssue[] | null>(null);

  export async function open(job: string) {
    issues = null;
    dialog.open();
    try {
      issues = await app.issues(job);
    } catch (err) {
      app.error = app.describeError(err);
      issues = [];
    }
  }
</script>

<Dialog bind:this={dialog} title={app.t('issues.title')}>
  {#if issues === null}
    <p>{app.t('common.loading')}</p>
  {:else}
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
