<script lang="ts">
  // Include and exclude patterns of a referenced folder (ADR 0024).
  import type { StorageRoot } from '../lib/api-types';
  import { parsePatterns } from '../lib/jobs';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';

  let dialog: Dialog;
  let folder = $state<StorageRoot | null>(null);
  let include = $state('');
  let exclude = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  const scanning = $derived(!!folder && app.activeJobs.some((j) => j.storage_root_id === folder!.id));

  export function open(target: StorageRoot) {
    folder = target;
    include = (target.scan_filter?.include ?? []).join('\n');
    exclude = (target.scan_filter?.exclude ?? []).join('\n');
    error = null;
    busy = false;
    dialog.open();
  }

  async function save(thenScan: boolean) {
    if (!folder) return;
    busy = true;
    error = await app.setScanFilter(folder.id, { include: parsePatterns(include), exclude: parsePatterns(exclude) });
    busy = false;
    if (error) return;
    dialog.close();
    if (thenScan) await app.scan(folder.id);
  }
</script>

<Dialog bind:this={dialog} title={app.t('rules.title', { folder: folder?.display_name ?? '' })}>
  <form
    class="form"
    onsubmit={(event) => {
      event.preventDefault();
      void save(false);
    }}
  >
    <p class="lead">{app.t('rules.lead')}</p>
    <label class="field">
      <span>{app.t('rules.include')}</span>
      <textarea bind:value={include} rows="3" spellcheck="false" placeholder={app.t('rules.includeHint')}></textarea>
    </label>
    <label class="field">
      <span>{app.t('rules.exclude')}</span>
      <textarea bind:value={exclude} rows="4" spellcheck="false" placeholder={app.t('rules.excludeHint')}></textarea>
    </label>
    <p class="note">{app.t('rules.note')}</p>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    <div class="actions">
      <button class="button primary" type="button" disabled={busy || scanning} onclick={() => void save(true)}>
        {app.t('rules.saveAndScan')}
      </button>
      <button class="button" type="submit" disabled={busy}>{app.t('rules.save')}</button>
      <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
    </div>
  </form>
</Dialog>

<style>
  .lead,
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
  }
  textarea {
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: 13px;
    resize: vertical;
  }
</style>
