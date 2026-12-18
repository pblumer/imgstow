<script lang="ts">
  // Import wizard (IMP-01): managed folder once, then source and layout, a
  // dry-run preview of every planned operation, the copy with progress, and
  // the result. The source is only read; nothing is copied before "Import".
  import type { ImportAction, ImportItem, ImportLayout } from '../lib/api-types';
  import { formatBytes } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import FolderField from './FolderField.svelte';

  const LAYOUTS: ImportLayout[] = ['year_month', 'year_month_day', 'year', 'flat'];
  const PREVIEW_ITEMS = 100;

  let dialog: Dialog;
  let managedPath = $state('');
  let source = $state('');
  let layout = $state<ImportLayout>('year_month');
  let error = $state<string | null>(null);
  let busy = $state(false);
  let filter = $state<ImportAction | null>(null);
  let items = $state.raw<ImportItem[]>([]);
  let itemsFor = '';

  const current = $derived(app.currentImport);
  const job = $derived(app.importJob);
  const step = $derived(
    !app.managedFolder
      ? 'setup'
      : !current
        ? 'source'
        : current.status === 'planning'
          ? 'planning'
          : current.status === 'copying'
            ? 'copying'
            : current.status === 'finished'
              ? 'done'
              : current.status === 'failed'
                ? 'failed'
                : 'preview',
  );
  const resumed = $derived(!!current && current.status === 'planned' && current.summary.committed > 0);

  export async function open() {
    error = null;
    managedPath = '';
    source = '';
    filter = null;
    items = [];
    itemsFor = '';
    dialog.open();
    await app.loadOpenImport();
  }

  // The preview list follows the plan and the chosen filter.
  $effect(() => {
    const key = current && ['planned', 'finished'].includes(current.status) ? `${current.id}:${current.status}:${filter}` : '';
    if (!key || key === itemsFor) return;
    itemsFor = key;
    void app.api
      .importItems(current!.id, filter, null, PREVIEW_ITEMS)
      .then((list) => {
        if (itemsFor === key) items = list;
      })
      .catch((err: unknown) => (error = app.describeError(err)));
  });

  async function setUp(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = await app.addManagedFolder(managedPath);
    busy = false;
  }

  async function plan(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = await app.planImport(source, layout);
    busy = false;
  }

  function example(l: ImportLayout): string {
    switch (l) {
      case 'year_month':
        return '2024/03/IMG_0042.jpg';
      case 'year_month_day':
        return '2024/03/17/IMG_0042.jpg';
      case 'year':
        return '2024/IMG_0042.jpg';
      case 'flat':
        return 'IMG_0042.jpg';
    }
  }

  function another() {
    app.currentImport = null;
    source = '';
    error = null;
  }

  const bytes = (n: number) => formatBytes(app.locale, n);
</script>

<Dialog bind:this={dialog} title={app.t('import.title')} wide>
  {#if step === 'setup'}
    <form class="form" onsubmit={setUp}>
      <p>{app.t('import.setupText')}</p>
      <FolderField
        id="managed-folder"
        bind:value={managedPath}
        label={app.t('import.managedLabel')}
        hint={app.t('import.managedHint')}
      />
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !managedPath.trim()}>
          {app.t('import.setupSubmit')}
        </button>
        <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
      </div>
    </form>
  {:else if step === 'source'}
    <form class="form" onsubmit={plan}>
      <p class="muted">
        {app.t('import.target', { folder: app.managedFolder?.location ?? '' })}
      </p>
      <FolderField id="import-source" bind:value={source} label={app.t('import.sourceLabel')} />
      <fieldset>
        <legend>{app.t('import.layout')}</legend>
        {#each LAYOUTS as l (l)}
          <label class="choice">
            <input type="radio" name="layout" value={l} bind:group={layout} />
            <span>{app.t(`import.layout.${l}`)}</span>
            <code>{example(l)}</code>
          </label>
        {/each}
      </fieldset>
      <p class="note">{app.t('import.sourceNote')}</p>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !source.trim()}>
          {app.t('import.planSubmit')}
        </button>
        <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
      </div>
    </form>
  {:else if current && (step === 'planning' || step === 'copying')}
    <div class="form" role="status" aria-live="polite">
      <p>
        {step === 'planning'
          ? app.t('import.planning', { source: current.source })
          : app.t('import.copying', { target: app.managedFolder?.display_name ?? '' })}
      </p>
      <progress max={Math.max(1, job?.discovered ?? 0)} value={job?.processed ?? 0}></progress>
      <p class="muted">
        {step === 'planning'
          ? app.t('import.planningProgress', { processed: job?.processed ?? 0, discovered: job?.discovered ?? 0 })
          : app.t('import.copyingProgress', { copied: job?.added ?? 0, total: job?.discovered ?? 0 })}
      </p>
      <div class="actions">
        {#if job}
          <button
            class="button"
            type="button"
            disabled={app.cancelling.has(job.id)}
            onclick={() => void app.cancel(job.id)}
          >
            {app.cancelling.has(job.id) ? app.t('status.cancelling') : app.t('common.cancel')}
          </button>
        {/if}
        <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('import.background')}</button>
      </div>
    </div>
  {:else if current && (step === 'preview' || step === 'done')}
    {@const s = current.summary}
    <div class="form">
      {#if step === 'done'}
        <p class="result" role="status">
          {app.tp('import.done', s.committed)}{s.duplicates > 0 ? ` ${app.tp('import.doneDuplicates', s.duplicates)}` : ''}
        </p>
      {:else if current.message}
        <p class="message" role="status">{current.message}</p>
      {/if}
      <dl class="summary">
        <div>
          <dt>{app.t('import.found')}</dt>
          <dd>{app.tp('import.files', s.files)} · {bytes(s.bytes)}</dd>
          <dd class="muted">
            {app.tp('import.photos', s.photos)}{s.raws > 0 ? ` · ${app.tp('import.raws', s.raws)}` : ''} ·
            {app.tp('import.videos', s.videos)}
          </dd>
          {#if s.formats.length > 0}
            <dd class="muted">{s.formats.map((f) => `${f.format.toUpperCase()} ${f.count}`).join(' · ')}</dd>
          {/if}
        </div>
        <div>
          <dt>{step === 'done' ? app.t('import.copied') : app.t('import.toCopy')}</dt>
          <dd>
            <strong>{app.tp('import.files', step === 'done' ? s.committed : s.to_copy - s.committed)}</strong>
            {#if step !== 'done'}· {bytes(s.copy_bytes)}{/if}
          </dd>
          {#if s.renamed > 0}<dd class="muted">{app.tp('import.renamed', s.renamed)}</dd>{/if}
        </div>
        <div>
          <dt>{app.t('import.skipped')}</dt>
          <dd>{app.tp('import.duplicates', s.duplicates)}</dd>
          {#if s.unreadable + s.failed > 0}
            <dd class="problem">{app.tp('import.problems', s.unreadable + s.failed)}</dd>
          {/if}
        </div>
      </dl>

      <div class="filters" role="group" aria-label={app.t('import.filter')}>
        {#each [null, 'copy', 'duplicate', 'error'] as const as f (f ?? 'all')}
          <button class="chip" class:active={filter === f} type="button" aria-pressed={filter === f} onclick={() => (filter = f)}>
            {app.t(`import.filter.${f ?? 'all'}`)}
          </button>
        {/each}
      </div>
      <div class="list">
        <table>
          <thead>
            <tr>
              <th scope="col">{app.t('import.colSource')}</th>
              <th scope="col">{app.t('import.colAction')}</th>
              <th scope="col">{app.t('import.colTarget')}</th>
            </tr>
          </thead>
          <tbody>
            {#each items as item (item.seq)}
              <tr>
                <td class="path" title={item.source_path}>{item.source_path}</td>
                <td class:problem={item.action === 'error' || item.state === 'failed'}>
                  {item.state === 'failed' || item.state === 'committed'
                    ? app.t(`import.state.${item.state}`)
                    : app.t(`import.action.${item.action}`)}
                  {#if item.renamed}<span class="muted"> · {app.t('import.renamedShort')}</span>{/if}
                </td>
                <td class="path" title={item.message ?? item.target_path ?? ''}>
                  {item.target_path ??
                    (item.action === 'duplicate'
                      ? app.t(item.duplicate_of ? 'import.reason.inLibrary' : 'import.reason.inImport')
                      : (item.message ?? ''))}
                </td>
              </tr>
            {:else}
              <tr><td colspan="3" class="muted">{app.t('import.noItems')}</td></tr>
            {/each}
          </tbody>
        </table>
        {#if items.length === PREVIEW_ITEMS}<p class="muted">{app.t('import.firstItems', { count: PREVIEW_ITEMS })}</p>{/if}
      </div>

      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        {#if step === 'preview'}
          <button
            class="button primary"
            type="button"
            disabled={s.to_copy - s.committed - s.failed <= 0}
            onclick={() => void app.startImport()}
          >
            {resumed ? app.t('import.continue') : app.tp('import.start', s.to_copy)}
          </button>
          <button class="button quiet" type="button" onclick={() => void app.discardImport()}>
            {app.t('import.discard')}
          </button>
        {:else}
          <button class="button primary" type="button" onclick={() => dialog.close()}>{app.t('common.close')}</button>
          <button class="button quiet" type="button" onclick={another}>{app.t('import.another')}</button>
        {/if}
      </div>
      {#if step === 'preview'}<p class="note">{app.t('import.copyNote')}</p>{/if}
    </div>
  {:else if current && step === 'failed'}
    <div class="form">
      <p class="error-text" role="alert">{current.message ?? app.t('import.failed')}</p>
      <div class="actions">
        <button class="button primary" type="button" onclick={() => void app.discardImport()}>{app.t('import.discard')}</button>
      </div>
    </div>
  {/if}
</Dialog>

<style>
  .form {
    display: grid;
    gap: var(--space-4);
  }
  .form > p {
    margin: 0;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-2);
  }
  legend {
    padding: 0;
    margin-bottom: var(--space-2);
    font-weight: 600;
  }
  .choice {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: center;
    gap: var(--space-2);
  }
  code {
    color: var(--muted);
    font-size: 12px;
  }
  .note,
  .muted {
    color: var(--muted);
    font-size: 12.5px;
  }
  .note {
    margin: 0;
  }
  progress {
    width: 100%;
  }
  .result {
    font-weight: 600;
  }
  .message {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-small);
    background: var(--surface);
  }
  .summary {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--space-4);
    margin: 0;
  }
  .summary dt {
    color: var(--muted);
    font-size: 12px;
    margin-bottom: var(--space-1);
  }
  .summary dd {
    margin: 0;
  }
  .problem {
    color: var(--danger);
  }
  .filters {
    display: flex;
    gap: var(--space-2);
  }
  .chip {
    border: 1px solid var(--border);
    background: transparent;
    border-radius: 999px;
    padding: 2px 10px;
    font: inherit;
    font-size: 12.5px;
    color: inherit;
    cursor: pointer;
  }
  .chip.active {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  .list {
    max-height: 280px;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12.5px;
    table-layout: fixed;
  }
  th,
  td {
    text-align: left;
    padding: 4px var(--space-2);
    border-bottom: 1px solid var(--border);
  }
  th {
    position: sticky;
    top: 0;
    background: var(--surface);
    font-weight: 600;
  }
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .list > p {
    margin: var(--space-2);
  }
</style>
