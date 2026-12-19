<script lang="ts">
  // Metadata export (LIB-04.4): what is included and what is not, the target
  // folder, progress, and the result. Originals and existing sidecars are never
  // written; the XMP files exist only inside the export.
  import { isActive } from '../lib/api';
  import type { Export } from '../lib/api-types';
  import { formatBytes, formatTimestamp } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import FolderField from './FolderField.svelte';

  let { onApply }: { onApply?: () => void } = $props();

  let dialog: Dialog;
  let parent = $state('');
  let includeTrashed = $state(false);
  let includeOriginals = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let current = $state<Export | null>(null);
  let recent = $state.raw<Export[]>([]);

  const job = $derived(current ? app.jobs.find((j) => j.id === current!.job_id) : undefined);
  const running = $derived(!!current && current.status === 'running');

  export async function open() {
    error = null;
    includeTrashed = false;
    includeOriginals = false;
    dialog.open();
    await loadRecent();
    current = recent.find((e) => e.status === 'running') ?? null;
    if (!parent && recent[0]) parent = recent[0].parent;
  }

  async function loadRecent() {
    const library = app.libraryId;
    if (!library) return;
    try {
      // Photo exports (EDIT-01) have their own dialog.
      recent = (await app.api.exports(library)).filter((e) => e.kind === 'metadata');
    } catch (err) {
      error = app.describeError(err);
    }
  }

  // The job finished (event or polling): read the export's final state.
  $effect(() => {
    if (!current || current.status !== 'running' || !job || isActive(job)) return;
    const id = current.id;
    void app.api.getExport(id).then(
      (e) => {
        if (current?.id === id) current = e;
        void loadRecent();
      },
      (err) => (error = app.describeError(err)),
    );
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    const library = app.libraryId;
    if (!library || !parent.trim()) return;
    busy = true;
    error = null;
    try {
      current = await app.api.createExport(library, parent.trim(), includeTrashed, includeOriginals);
      app.followNewJob();
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  function path(e: Export): string {
    const sep = e.parent.includes('\\') && !e.parent.includes('/') ? '\\' : '/';
    return `${e.parent.replace(/[\\/]$/, '')}${sep}${e.folder}`;
  }
</script>

<Dialog bind:this={dialog} title={app.t('export.title')} wide>
  <p>{app.t('export.intro')}</p>
  <ul class="facts">
    <li>{app.t('export.includes')}</li>
    <li>{app.t('export.xmp')}</li>
    <li>{app.t('export.notIncluded')}</li>
  </ul>

  {#if current && current.status === 'running'}
    <div class="progress" role="status">
      <progress max={Math.max(1, job?.discovered ?? 1)} value={job?.processed ?? 0}></progress>
      <span>{app.t('export.progress', { processed: job?.processed ?? 0, discovered: job?.discovered ?? 0 })}</span>
      {#if job && isActive(job)}
        <button class="button" type="button" disabled={app.cancelling.has(job.id)} onclick={() => void app.cancel(job.id)}
          >{app.t('status.export.cancel')}</button
        >
      {/if}
    </div>
  {:else if current && current.status === 'finished'}
    <div class="result" role="status">
      <strong>{app.tp(current.include_originals ? 'export.doneFull' : 'export.done', current.assets)}</strong>
      <code>{path(current)}</code>
      <span class="muted">{app.tp('export.files', current.files, { size: formatBytes(app.locale, current.bytes) })}</span>
      {#if job && job.warning_count > 0}
        <span class="muted">{app.tp('export.skipped', job.warning_count)}</span>
      {/if}
    </div>
  {:else if current}
    <p class="error-text" role="alert">{current.message ?? app.t(current.status === 'cancelled' ? 'job.cancelled' : 'job.failed')}</p>
  {/if}

  {#if !running}
    <form onsubmit={start}>
      <FolderField id="export-parent" bind:value={parent} label={app.t('export.target')} hint={app.t('export.targetHint')} />
      <label class="check">
        <input type="checkbox" bind:checked={includeTrashed} />
        {app.t('export.includeTrashed')}
      </label>
      <label class="check">
        <input type="checkbox" bind:checked={includeOriginals} />
        <span>{app.t('export.includeOriginals')}<br /><span class="muted">{app.t('export.includeOriginalsHint')}</span></span>
      </label>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        {#if onApply}
          <button
            class="button quiet"
            type="button"
            onclick={() => {
              dialog.close();
              onApply?.();
            }}>{app.t('applyExport.open')}</button
          >
        {/if}
        <button class="button primary" type="submit" disabled={busy || !parent.trim()}>{app.t('export.start')}</button>
      </div>
    </form>
  {/if}

  {#if recent.some((e) => e.status === 'finished')}
    <section>
      <h3>{app.t('export.recent')}</h3>
      <ul class="recent">
        {#each recent.filter((e) => e.status === 'finished').slice(0, 5) as e (e.id)}
          <li>
            <span>{e.finished_at ? formatTimestamp(app.locale, e.finished_at) : ''}</span>
            <code title={path(e)}>{path(e)}</code>
            <span class="muted">{app.tp('export.assets', e.assets)}</span>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</Dialog>

<style>
  p {
    margin: 0;
    max-width: 70ch;
  }
  .facts {
    margin: 0;
    padding-left: 1.2em;
    display: grid;
    gap: var(--space-1);
    color: var(--muted);
    font-size: 13px;
  }
  form {
    display: grid;
    gap: var(--space-3);
  }
  .check {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
  .progress {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: var(--space-2);
    align-items: center;
  }
  .progress progress {
    grid-column: 1 / -1;
    width: 100%;
  }
  .result {
    display: grid;
    gap: var(--space-1);
    padding: var(--space-3);
    border-radius: var(--radius-small);
    background: var(--surface);
  }
  code {
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .muted {
    color: var(--muted);
    font-size: 12.5px;
  }
  h3 {
    font-size: 13px;
    margin: 0 0 var(--space-2);
  }
  .recent {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-1);
    font-size: 12.5px;
  }
  .recent li {
    display: grid;
    grid-template-columns: auto 1fr auto;
    gap: var(--space-3);
    align-items: baseline;
  }
  .recent code {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    overflow-wrap: normal;
  }
</style>
