<script lang="ts">
  // Applying an imgstow export to this library (LIB-04.4 roundtrip, ADR 0022):
  // choose the export folder and a mode, read the preview, then apply exactly
  // the previewed export. Media are found by content, not by name; nothing is
  // removed and originals are not changed.
  import { isActive } from '../lib/api';
  import type { ApplyExportSummary, ApplyMode, Job } from '../lib/api-types';
  import { formatTimestamp } from '../lib/format';
  import type { PluralKey } from '../lib/i18n';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import FolderField from './FolderField.svelte';

  let dialog: Dialog;
  let folder = $state('');
  let mode = $state<ApplyMode>('fill');
  let busy = $state(false);
  let error = $state<string | null>(null);
  let preview = $state.raw<ApplyExportSummary | null>(null);
  let jobId = $state<string | null>(null);

  const job = $derived<Job | undefined>(jobId ? app.jobs.find((j) => j.id === jobId) : undefined);

  export function open() {
    error = null;
    preview = null;
    jobId = null;
    mode = 'fill';
    dialog.open();
  }

  async function showPreview(event?: SubmitEvent) {
    event?.preventDefault();
    const library = app.libraryId;
    if (!library || !folder.trim()) return;
    busy = true;
    error = null;
    preview = null;
    jobId = null;
    try {
      preview = await app.api.previewApplyExport(library, folder.trim(), mode);
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  async function apply() {
    const library = app.libraryId;
    if (!library || !preview) return;
    busy = true;
    error = null;
    try {
      const started = await app.api.applyExport(library, folder.trim(), mode, preview.manifest_sha256);
      jobId = started.id;
      app.followNewJob();
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  function changeMode(next: ApplyMode) {
    mode = next;
    if (preview) void showPreview();
  }

  /** Lines of the preview; zero counts are left out except for the matches. */
  const lines = $derived.by(() => {
    const p = preview;
    if (!p) return [];
    const out: string[] = [];
    const add = (key: PluralKey, count: number) => {
      if (count > 0) out.push(app.tp(key, count));
    };
    add('applyExport.marksChanged', p.marks_changed);
    add('applyExport.marksKept', p.marks_kept);
    add('applyExport.tagsAdded', p.tags_added);
    add('applyExport.albumsCreated', p.albums_created);
    add('applyExport.albumsExisting', p.albums_existing);
    add('applyExport.albumItems', p.album_items_added);
    add('applyExport.smartCreated', p.smart_albums_created);
    add('applyExport.smartExisting', p.smart_albums_existing);
    add('applyExport.editsAdded', p.edits_added);
    add('applyExport.editsKept', p.edits_kept);
    add('applyExport.skipped', p.albums_skipped + p.smart_albums_skipped);
    add('applyExport.unmatched', p.unmatched);
    add('applyExport.ambiguous', p.ambiguous);
    add('applyExport.trashed', p.trashed_ignored);
    return out;
  });

  const nothingToDo = $derived(
    !!preview &&
      preview.marks_changed +
        preview.tags_added +
        preview.albums_created +
        preview.album_items_added +
        preview.smart_albums_created +
        preview.edits_added ===
        0,
  );
</script>

<Dialog bind:this={dialog} title={app.t('applyExport.title')} wide>
  <p>{app.t('applyExport.intro')}</p>

  {#if job}
    <div class="result" role="status">
      {#if isActive(job)}
        <progress max={Math.max(1, job.discovered)} value={job.processed}></progress>
        <span>{app.t('applyExport.running')}</span>
      {:else if job.status === 'succeeded' || job.status === 'completed_with_errors'}
        <strong>{app.t('applyExport.done')}</strong>
        {#if job.message}<span class="muted">{job.message}</span>{/if}
        {#if job.warning_count + job.error_count > 0}
          <span class="muted">{app.t('applyExport.seeIssues', { count: job.warning_count + job.error_count })}</span>
        {/if}
      {:else}
        <p class="error-text" role="alert">{job.message ?? app.t(`job.${job.status}`)}</p>
      {/if}
    </div>
  {:else}
    <form onsubmit={showPreview}>
      <FolderField id="apply-export-folder" bind:value={folder} label={app.t('applyExport.folder')} hint={app.t('applyExport.folderHint')} />
      <fieldset>
        <legend>{app.t('applyExport.mode')}</legend>
        <label class="check">
          <input type="radio" name="apply-mode" checked={mode === 'fill'} onchange={() => changeMode('fill')} />
          <span>{app.t('applyExport.fill')}</span>
        </label>
        <label class="check">
          <input type="radio" name="apply-mode" checked={mode === 'export_wins'} onchange={() => changeMode('export_wins')} />
          <span>{app.t('applyExport.exportWins')}</span>
        </label>
      </fieldset>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button" type="submit" disabled={busy || !folder.trim()}>{app.t('applyExport.preview')}</button>
      </div>
    </form>

    {#if preview}
      <section class="result" aria-label={app.t('applyExport.previewTitle')}>
        <strong>{app.t('applyExport.from', { library: preview.library_name, date: formatTimestamp(app.locale, preview.exported_at) })}</strong>
        <span>{app.t('applyExport.matched', { matched: preview.matched, records: preview.records })}</span>
        <ul>
          {#each lines as line (line)}<li>{line}</li>{/each}
        </ul>
        {#if nothingToDo}<span class="muted">{app.t('applyExport.nothing')}</span>{/if}
        <span class="muted">{app.t('applyExport.safe')}</span>
      </section>
      <div class="actions">
        <button class="button primary" type="button" disabled={busy || nothingToDo} onclick={() => void apply()}
          >{app.t('applyExport.apply')}</button
        >
      </div>
    {/if}
  {/if}
</Dialog>

<style>
  p {
    margin: 0;
    max-width: 70ch;
  }
  form {
    display: grid;
    gap: var(--space-3);
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-1);
  }
  legend {
    font-weight: 600;
    margin-bottom: var(--space-1);
  }
  .check {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
  .result {
    display: grid;
    gap: var(--space-1);
    padding: var(--space-3);
    border-radius: var(--radius-small);
    background: var(--surface);
  }
  .result progress {
    width: 100%;
  }
  ul {
    margin: 0;
    padding-left: 1.2em;
    display: grid;
    gap: 2px;
  }
  .muted {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
