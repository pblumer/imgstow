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
  // Source: a folder the server can read, or files from this computer (upload).
  let mode = $state<'folder' | 'files'>('folder');
  let selected = $state.raw<File[]>([]);
  let dragging = $state(false);
  let upload = $state<{ sent: number; bytes: number } | null>(null);
  let controller: AbortController | null = null;
  const selectedBytes = $derived(selected.reduce((sum, f) => sum + f.size, 0));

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

  /** Opens the wizard; files dropped on the window come along as the source. */
  export async function open(files: File[] = []) {
    error = null;
    managedPath = '';
    source = '';
    mode = files.length > 0 ? 'files' : 'folder';
    selected = files;
    upload = null;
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
    if (mode === 'folder') {
      error = await app.planImport(source, layout);
    } else {
      controller = new AbortController();
      upload = { sent: 0, bytes: 0 };
      error = await app.uploadAndPlan(
        selected,
        layout,
        (sent, bytes) => (upload = { sent, bytes }),
        controller.signal,
      );
      controller = null;
      upload = null;
      if (!error && app.currentImport) selected = [];
    }
    busy = false;
  }

  function addFiles(list: FileList | null | undefined) {
    if (!list || list.length === 0) return;
    const known = new Set(selected.map((f) => `${f.name}:${f.size}:${f.lastModified}`));
    selected = [...selected, ...[...list].filter((f) => !known.has(`${f.name}:${f.size}:${f.lastModified}`))];
    mode = 'files';
  }

  function onDrop(event: DragEvent) {
    event.preventDefault();
    dragging = false;
    addFiles(event.dataTransfer?.files);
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
      {#if app.managedFolders.length > 1}
        <label class="target">
          <span>{app.t('import.targetChoice')}</span>
          <select
            id="import-target"
            value={app.managedFolder?.id}
            onchange={(e) => (app.importTargetId = e.currentTarget.value)}
            disabled={busy}
          >
            {#each app.managedFolders as folder (folder.id)}
              <option value={folder.id}>{folder.display_name} — {folder.location}</option>
            {/each}
          </select>
        </label>
      {:else}
        <p class="muted">
          {app.t('import.target', { folder: app.managedFolder?.location ?? '' })}
        </p>
      {/if}
      <fieldset disabled={busy}>
        <legend>{app.t('import.mode')}</legend>
        <label class="choice">
          <input type="radio" name="import-mode" value="folder" bind:group={mode} />
          <span>{app.t('import.mode.folder')}</span>
        </label>
        <label class="choice">
          <input type="radio" name="import-mode" value="files" bind:group={mode} />
          <span>{app.t('import.mode.files')}</span>
        </label>
      </fieldset>
      {#if mode === 'folder'}
        <FolderField id="import-source" bind:value={source} label={app.t('import.sourceLabel')} />
      {:else}
        <div
          class="drop"
          class:dragging
          role="group"
          aria-label={app.t('import.mode.files')}
          ondragover={(e) => {
            e.preventDefault();
            dragging = true;
          }}
          ondragleave={() => (dragging = false)}
          ondrop={onDrop}
        >
          <p>{app.t('import.dropHere')}</p>
          <label class="button small">
            {app.t('import.chooseFiles')}
            <input
              class="visually-hidden"
              type="file"
              multiple
              accept="image/*,video/*,.dng,.cr2,.cr3,.nef,.arw,.raf,.orf,.rw2,.heic,.heif"
              disabled={busy}
              onchange={(e) => {
                addFiles(e.currentTarget.files);
                e.currentTarget.value = '';
              }}
            />
          </label>
          {#if selected.length > 0}
            <p class="selected">
              {app.tp('import.selected', selected.length, { size: bytes(selectedBytes) })}
              <button class="button quiet small" type="button" disabled={busy} onclick={() => (selected = [])}
                >{app.t('import.clearFiles')}</button
              >
            </p>
          {/if}
        </div>
        {#if upload}
          <div class="upload" role="status">
            <progress max={selectedBytes || 1} value={upload.bytes}></progress>
            <span
              >{app.t('import.uploading', {
                sent: upload.sent,
                count: selected.length,
                bytes: bytes(upload.bytes),
                total: bytes(selectedBytes),
              })}</span
            >
            <button class="button small" type="button" onclick={() => controller?.abort()}>{app.t('common.cancel')}</button>
          </div>
        {/if}
      {/if}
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
      <p class="note">{app.t(mode === 'folder' ? 'import.sourceNote' : 'import.uploadNote')}</p>
      {#if mode === 'folder'}
        <p class="note">{app.t('import.deviceHint')}</p>
        <p class="note">{app.t('import.takeoutHint')}</p>
      {/if}
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button
          class="button primary"
          type="submit"
          disabled={busy || (mode === 'folder' ? !source.trim() : selected.length === 0)}
        >
          {app.t(mode === 'folder' ? 'import.planSubmit' : 'import.uploadSubmit')}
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
          {#if s.sidecars > 0}<dd class="muted">{app.tp('import.sidecars', s.sidecars)}</dd>{/if}
        </div>
        <div>
          <dt>{app.t('import.skipped')}</dt>
          <dd>{app.tp('import.duplicates', s.duplicates)}</dd>
          {#if s.unreadable + s.failed > 0}
            <dd class="problem">{app.tp('import.problems', s.unreadable + s.failed)}</dd>
          {/if}
        </div>
      </dl>
      {#if current.export}
        {@const x = current.export}
        <section class="takeout" aria-label={app.t('import.ownExport', { name: x.library_name })}>
          <p><strong>{app.t('import.ownExport', { name: x.library_name })}</strong></p>
          {#if x.trashed > 0}<p class="muted">{app.tp('import.ownExport.trashed', x.trashed)}</p>{/if}
          {#if step === 'preview'}<p class="note">{app.t('import.ownExport.note')}</p>{/if}
        </section>
      {/if}
      {#if current.takeout}
        {@const g = current.takeout}
        <section class="takeout" aria-label={app.t('import.takeout')}>
          <p>
            <strong>{app.t('import.takeout')}</strong>{#if g.archives > 0}
              · {app.tp('import.takeout.archives', g.archives)}{/if}
          </p>
          <p class="muted">
            {app.t('import.takeout.sidecars', {
              found: g.with_sidecar,
              total: g.with_sidecar + g.without_sidecar + g.ambiguous,
            })} · {app.tp('import.takeout.albums', g.albums)} · {app.tp('import.takeout.favorites', g.favorites)}
          </p>
          {#if g.ambiguous > 0}<p class="muted">{app.tp('import.takeout.ambiguous', g.ambiguous)}</p>{/if}
          {#if g.trashed > 0}<p class="muted">{app.tp('import.takeout.trashed', g.trashed)}</p>{/if}
          {#if step === 'preview'}<p class="note">{app.t('import.takeout.note')}</p>{/if}
        </section>
      {/if}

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
  .drop {
    border: 1px dashed var(--border);
    border-radius: var(--radius);
    padding: var(--space-4);
    display: grid;
    gap: var(--space-2);
    justify-items: start;
  }
  .drop.dragging {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .drop p {
    margin: 0;
  }
  .selected {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .upload {
    display: flex;
    gap: var(--space-3);
    align-items: center;
  }
  .upload progress {
    flex: 1;
  }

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
  .target {
    display: grid;
    gap: var(--space-1);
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
  .takeout {
    display: grid;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
  }
  .takeout p {
    margin: 0;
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
