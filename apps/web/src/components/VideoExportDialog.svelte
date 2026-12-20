<script lang="ts">
  // Export of videos (VID-01.2, VID-01.3; ADR 0044): each video is converted
  // with its edit (clip, turns, flips, sound) into a format the installed
  // FFmpeg can make, at a chosen size and quality, into a new folder outside
  // the library folders. Originals are only read; nothing is overwritten.
  import { isActive } from '../lib/api';
  import type { Export, VideoExportItem, VideoFormat, VideoFormatOption, VideoQuality } from '../lib/api-types';
  import { formatBytes } from '../lib/format';
  import { videoProgress } from '../lib/jobs';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import FolderField from './FolderField.svelte';

  const QUALITIES: VideoQuality[] = ['high', 'medium', 'small'];
  const SIZES = [null, 2160, 1080, 720, 480] as const;

  let dialog: Dialog;
  let items = $state.raw<VideoExportItem[]>([]);
  let formats = $state.raw<VideoFormatOption[] | null>(null);
  let parent = $state('');
  let format = $state<VideoFormat | null>(null);
  let quality = $state<VideoQuality>('medium');
  let size = $state<number | null>(null);
  let keepAudio = $state(true);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let current = $state<Export | null>(null);
  /** Videos of the finished export that were not converted, for a retry. */
  let failed = $state.raw<VideoExportItem[]>([]);

  const available = $derived((formats ?? []).filter((f) => f.available));
  const missing = $derived((formats ?? []).filter((f) => !f.available));
  const job = $derived(current ? app.jobs.find((j) => j.id === current!.job_id) : undefined);
  const running = $derived(!!current && current.status === 'running');
  const progress = $derived(job ? videoProgress(job) : { current: 1, total: items.length, percent: 0 });

  // The app hands over videos to export: take them and open.
  $effect(() => {
    const wanted = app.videoExport;
    if (!wanted) return;
    app.videoExport = null;
    items = wanted;
    error = null;
    current = null;
    failed = [];
    dialog.open();
    void loadFormats();
    void lastFolder();
  });

  async function loadFormats() {
    if (formats) return;
    try {
      formats = await app.api.videoFormats();
      format ??= formats.find((f) => f.available)?.format ?? null;
    } catch (err) {
      error = app.describeError(err);
    }
  }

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
    const jobId = job.id;
    const warnings = job.warning_count;
    void app.api.getExport(id).then(
      (e) => {
        if (current?.id === id) current = e;
      },
      (err) => (error = app.describeError(err)),
    );
    if (warnings > 0) {
      void app.api.jobIssues(jobId).then((issues) => {
        if (current?.id !== id) return;
        const ids = new Set(issues.map((i) => i.item));
        failed = items.filter((i) => ids.has(i.asset));
      });
    }
  });

  /** Exports again only the videos that were not converted, with the same settings. */
  function retry() {
    items = failed;
    failed = [];
    void run();
  }

  function start(event: SubmitEvent) {
    event.preventDefault();
    void run();
  }

  async function run() {
    const library = app.libraryId;
    if (!library || !format || !parent.trim() || items.length === 0) return;
    busy = true;
    error = null;
    try {
      current = await app.api.createVideoExport(library, {
        parent: parent.trim(),
        items,
        encoding: { format, quality, max_edge: size, keep_audio: keepAudio },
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
</script>

<Dialog bind:this={dialog} title={app.tp('videoExport.title', items.length)} wide>
  <p>{app.t('videoExport.intro')}</p>

  {#if current && current.status === 'running'}
    <div class="progress" role="status">
      <progress max="100" value={progress.percent} aria-label={app.t('videoExport.progressLabel')}></progress>
      <span>{app.t('videoExport.progress', progress)}</span>
      {#if job && isActive(job)}
        <button class="button" type="button" disabled={app.cancelling.has(job.id)} onclick={() => void app.cancel(job.id)}
          >{app.t('status.export.cancel')}</button
        >
      {/if}
    </div>
  {:else if current && current.status === 'finished'}
    <div class="result" role="status">
      <strong>{app.tp('videoExport.done', current.assets)}</strong>
      <code>{path(current)}</code>
      <span class="muted">{app.tp('export.files', current.files, { size: formatBytes(app.locale, current.bytes) })}</span>
      {#if job && job.warning_count > 0}
        <span class="muted">{app.tp('videoExport.skipped', job.warning_count)}</span>
      {/if}
      {#if failed.length > 0}
        <button class="button retry" type="button" disabled={busy} onclick={retry}>{app.tp('videoExport.retry', failed.length)}</button>
      {/if}
    </div>
  {:else if current}
    <p class="error-text" role="alert">{current.message ?? app.t(current.status === 'cancelled' ? 'job.cancelled' : 'job.failed')}</p>
  {/if}

  {#if !running}
    {#if formats && available.length === 0}
      <p class="error-text" role="alert">{app.t('videoExport.noFormats')}</p>
    {/if}
    <form onsubmit={start}>
      <div class="grid">
        <label for="video-format">{app.t('videoExport.format')}</label>
        <select id="video-format" bind:value={format} disabled={available.length === 0}>
          {#each available as f (f.format)}
            <option value={f.format}>{app.t(`videoExport.format.${f.format}`)}</option>
          {/each}
        </select>

        <label for="video-size">{app.t('videoExport.size')}</label>
        <select
          id="video-size"
          value={size === null ? 'full' : String(size)}
          onchange={(e) => (size = e.currentTarget.value === 'full' ? null : Number(e.currentTarget.value))}
        >
          {#each SIZES as s (s)}
            <option value={s === null ? 'full' : String(s)}
              >{s === null ? app.t('videoExport.size.full') : app.t('videoExport.size.edge', { edge: s })}</option
            >
          {/each}
        </select>

        <label for="video-quality">{app.t('videoExport.quality')}</label>
        <select id="video-quality" bind:value={quality}>
          {#each QUALITIES as q (q)}
            <option value={q}>{app.t(`videoExport.quality.${q}`)}</option>
          {/each}
        </select>
      </div>
      {#if format}
        <p class="hint">{app.t(`videoExport.formatHint.${format}`)}</p>
      {/if}
      {#if missing.length > 0}
        <p class="hint">
          {app.t('videoExport.missing', {
            formats: missing.map((f) => app.t(`videoExport.format.${f.format}`)).join(', '),
          })}
        </p>
      {/if}
      <label class="check">
        <input type="checkbox" bind:checked={keepAudio} />
        <span>{app.t('videoExport.keepAudio')}<br /><span class="muted">{app.t('videoExport.keepAudioHint')}</span></span>
      </label>

      <FolderField id="video-export-parent" bind:value={parent} label={app.t('export.target')} hint={app.t('videoExport.targetHint')} />
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !format || !parent.trim() || items.length === 0}
          >{app.t('videoExport.start')}</button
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
  .check {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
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
  .retry {
    justify-self: start;
  }
  .result code {
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
</style>
