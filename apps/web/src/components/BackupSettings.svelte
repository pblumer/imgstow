<script lang="ts">
  // Guided backup of the catalog for administrators (OPS-01.1, ADR 0061).
  // The backup goes into a folder on the machine of the service; restoring
  // is a command with the service stopped (docs/operations/backup.md).
  import type { BackupReport } from '../lib/api-types';
  import { formatBytes } from '../lib/format';
  import { app } from '../lib/state.svelte';

  let target = $state('');
  let busy = $state(false);
  let error = $state<string | null>(null);
  let report = $state<BackupReport | null>(null);

  const isAdmin = $derived(app.user ? app.user.is_admin : true);
  const rows = $derived(report ? Object.values(report.manifest.tables).reduce((a, b) => a + b, 0) : 0);

  async function create(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    report = null;
    try {
      report = await app.api.createBackup(target.trim());
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }
</script>

{#if isAdmin}
  <details class="section">
    <summary>{app.t('backup.title')}</summary>
    <p class="muted">{app.t('backup.lead')}</p>
    <ul class="muted steps">
      <li>{app.t('backup.notIncludedCredentials')}</li>
      <li>{app.t('backup.notIncludedOriginals')}</li>
      <li>{app.t('backup.rule321')}</li>
    </ul>
    <form class="inline" onsubmit={create}>
      <label class="grow">
        {app.t('backup.target')}
        <input class="input" type="text" bind:value={target} placeholder="/srv/backups" autocomplete="off" />
      </label>
      <button class="button" type="submit" disabled={busy || !target.trim()}>{app.t('backup.create')}</button>
    </form>
    {#if busy}<p class="muted" role="status">{app.t('backup.busy')}</p>{/if}
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    {#if report}
      <div class="done" role="status">
        <p>{app.t('backup.done')}</p>
        <code>{report.path}</code>
        <p class="muted">
          {app.t('backup.summary', {
            size: formatBytes(app.locale, report.manifest.catalog.size),
            tables: Object.keys(report.manifest.tables).length,
            rows,
          })}
        </p>
        <p class="muted">SHA-256 <code class="hash">{report.manifest.catalog.sha256}</code></p>
        <p class="muted">{app.t('backup.restoreHint')}</p>
      </div>
    {/if}
  </details>
{/if}

<style>
  .section summary {
    font-weight: 600;
    cursor: pointer;
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
    margin: var(--space-2) 0 0;
  }
  .steps {
    padding-left: var(--space-4);
  }
  .inline {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: end;
    margin-top: var(--space-3);
  }
  .grow {
    display: grid;
    gap: 2px;
    flex: 1 1 16rem;
  }
  .done {
    margin-top: var(--space-3);
    display: grid;
    gap: var(--space-1);
  }
  .done p {
    margin: 0;
  }
  code {
    overflow-wrap: anywhere;
  }
  .hash {
    font-size: 11.5px;
  }
</style>
