<script lang="ts">
  // Export of edited photos (EDIT-01): format, size, quality, metadata options
  // and the target folder. The pictures go into a new folder outside the
  // library folders, so no file and never an original is replaced.
  import { isActive } from '../lib/api';
  import type { Export, PhotoExportItem, PhotoFormat } from '../lib/api-types';
  import { formatBytes } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import FolderField from './FolderField.svelte';

  const FORMATS: PhotoFormat[] = ['jpeg', 'png', 'tiff', 'webp'];
  const SIZES = [null, 4096, 2048, 1600, 1080] as const;

  let dialog: Dialog;
  let items = $state.raw<PhotoExportItem[]>([]);
  let parent = $state('');
  let format = $state<PhotoFormat>('jpeg');
  let quality = $state(90);
  let size = $state<number | null>(null);
  let custom = $state(false);
  let customEdge = $state(3000);
  let sixteenBit = $state(false);
  let sidecars = $state(true);
  let includeGps = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let current = $state<Export | null>(null);

  const lossy = $derived(format === 'jpeg' || format === 'webp');
  const deep = $derived(format === 'png' || format === 'tiff');
  const job = $derived(current ? app.jobs.find((j) => j.id === current!.job_id) : undefined);
  const running = $derived(!!current && current.status === 'running');

  // The app hands over photos to export: take them and open.
  $effect(() => {
    const wanted = app.photoExport;
    if (!wanted) return;
    app.photoExport = null;
    items = wanted;
    error = null;
    current = null;
    dialog.open();
    void lastFolder();
  });

  async function lastFolder() {
    const library = app.libraryId;
    if (parent || !library) return;
    try {
      const recent = await app.api.exports(library);
      if (!parent && recent[0]) parent = recent[0].parent;
    } catch {
      // Only a suggestion.
    }
  }

  // The job finished: read the export's final state.
  $effect(() => {
    if (!current || current.status !== 'running' || !job || isActive(job)) return;
    const id = current.id;
    void app.api.getExport(id).then(
      (e) => {
        if (current?.id === id) current = e;
      },
      (err) => (error = app.describeError(err)),
    );
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    const library = app.libraryId;
    if (!library || !parent.trim() || items.length === 0) return;
    busy = true;
    error = null;
    try {
      current = await app.api.createPhotoExport(library, {
        parent: parent.trim(),
        items,
        encoding: {
          format,
          quality,
          max_edge: custom ? Math.round(customEdge) : size,
          sixteen_bit: deep && sixteenBit,
        },
        sidecars,
        include_gps: sidecars && includeGps,
      });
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

  function chooseSize(value: string) {
    custom = value === 'custom';
    size = custom || value === 'full' ? null : Number(value);
  }
</script>

<Dialog bind:this={dialog} title={app.tp('photoExport.title', items.length)} wide>
  <p>{app.t('photoExport.intro')}</p>

  {#if current && current.status === 'running'}
    <div class="progress" role="status">
      <progress max={Math.max(1, job?.discovered ?? 1)} value={job?.processed ?? 0}></progress>
      <span>{app.t('photoExport.progress', { processed: job?.processed ?? 0, discovered: job?.discovered ?? 0 })}</span>
      {#if job && isActive(job)}
        <button class="button" type="button" disabled={app.cancelling.has(job.id)} onclick={() => void app.cancel(job.id)}
          >{app.t('status.export.cancel')}</button
        >
      {/if}
    </div>
  {:else if current && current.status === 'finished'}
    <div class="result" role="status">
      <strong>{app.tp('photoExport.done', current.assets)}</strong>
      <code>{path(current)}</code>
      <span class="muted">{app.tp('export.files', current.files, { size: formatBytes(app.locale, current.bytes) })}</span>
      {#if job && job.warning_count > 0}
        <span class="muted">{app.tp('photoExport.skipped', job.warning_count)}</span>
      {/if}
    </div>
  {:else if current}
    <p class="error-text" role="alert">{current.message ?? app.t(current.status === 'cancelled' ? 'job.cancelled' : 'job.failed')}</p>
  {/if}

  {#if !running}
    <form onsubmit={start}>
      <div class="grid">
        <label for="photo-format">{app.t('photoExport.format')}</label>
        <select id="photo-format" bind:value={format}>
          {#each FORMATS as f (f)}
            <option value={f}>{app.t(`photoExport.format.${f}`)}</option>
          {/each}
        </select>

        <label for="photo-size">{app.t('photoExport.size')}</label>
        <div class="inline">
          <select
            id="photo-size"
            value={custom ? 'custom' : size === null ? 'full' : String(size)}
            onchange={(e) => chooseSize(e.currentTarget.value)}
          >
            {#each SIZES as s (s)}
              <option value={s === null ? 'full' : String(s)}
                >{s === null ? app.t('photoExport.size.full') : app.t('photoExport.size.edge', { edge: s })}</option
              >
            {/each}
            <option value="custom">{app.t('photoExport.size.custom')}</option>
          </select>
          {#if custom}
            <input
              type="number"
              min="16"
              max="65535"
              bind:value={customEdge}
              aria-label={app.t('photoExport.size.customEdge')}
            />
            <span class="muted">px</span>
          {/if}
        </div>

        {#if lossy}
          <label for="photo-quality">{app.t('photoExport.quality')}</label>
          <div class="inline">
            <input id="photo-quality" type="range" min="1" max="100" bind:value={quality} />
            <output for="photo-quality">{quality}</output>
          </div>
        {/if}
      </div>
      <p class="hint">{app.t('photoExport.colour')}</p>

      {#if deep}
        <label class="check">
          <input type="checkbox" bind:checked={sixteenBit} />
          {app.t('photoExport.sixteenBit')}
        </label>
      {/if}
      <label class="check">
        <input type="checkbox" bind:checked={sidecars} />
        <span>{app.t('photoExport.sidecars')}<br /><span class="muted">{app.t('photoExport.sidecarsHint')}</span></span>
      </label>
      <label class="check indent">
        <input type="checkbox" bind:checked={includeGps} disabled={!sidecars} />
        {app.t('photoExport.gps')}
      </label>

      <FolderField id="photo-export-parent" bind:value={parent} label={app.t('export.target')} hint={app.t('photoExport.targetHint')} />
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !parent.trim() || items.length === 0}
          >{app.t('photoExport.start')}</button
        >
      </div>
    </form>
  {/if}
</Dialog>

<style>
  form {
    display: grid;
    gap: var(--space-3);
  }
  .grid {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-2) var(--space-3);
    align-items: center;
  }
  .grid select {
    justify-self: start;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .inline input[type='number'] {
    width: 7em;
  }
  .inline input[type='range'] {
    flex: 1;
    max-width: 260px;
  }
  .check {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .check.indent {
    margin-left: var(--space-5);
  }
  .hint,
  .muted {
    color: var(--muted);
    font-size: 0.9em;
  }
  .hint {
    margin: 0;
  }
  .progress,
  .result {
    display: grid;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .result code {
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
</style>
