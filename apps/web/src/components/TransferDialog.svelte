<script lang="ts">
  // Copy or move media to other storage (STO-03, ADR 0049): the selection or a
  // whole storage root, into a managed folder or managed S3 storage. The plan
  // says what will be copied before anything happens; a move deletes originals
  // only in managed storage, after the copy is verified.
  import { isActive } from '../lib/api';
  import type { Transfer, TransferMode } from '../lib/api-types';
  import { formatBytes } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';

  let dialog: Dialog;
  let assets = $state.raw<string[]>([]);
  let fromRoot = $state<string>('');
  let whole = $state(false);
  let target = $state<string>('');
  let mode = $state<TransferMode>('copy');
  let busy = $state(false);
  let error = $state<string | null>(null);
  let current = $state<Transfer | null>(null);

  const job = $derived(current?.copy_job_id ? app.jobs.find((j) => j.id === current!.copy_job_id) : undefined);
  const copying = $derived(current?.status === 'copying');
  const sources = $derived(app.folders.filter((f) => f.id !== target));

  // The app hands over the media to transfer: take them and open.
  $effect(() => {
    const wanted = app.transferAssets;
    if (!wanted) return;
    app.transferAssets = null;
    assets = wanted;
    whole = wanted.length === 0;
    target = app.managedFolders[0]?.id ?? '';
    fromRoot = app.folders.find((f) => f.id !== target)?.id ?? '';
    mode = 'copy';
    error = null;
    current = null;
    dialog.open();
  });

  // The job finished: read the transfer's final state.
  $effect(() => {
    if (!current || current.status !== 'copying' || !job || isActive(job)) return;
    const id = current.id;
    void app.api.getTransfer(id).then(
      (t) => {
        if (current?.id === id) current = t;
      },
      (err) => (error = app.describeError(err)),
    );
  });

  async function plan(event: SubmitEvent) {
    event.preventDefault();
    const library = app.libraryId;
    if (!library || !target) return;
    busy = true;
    error = null;
    try {
      current = await app.api.createTransfer(library, {
        assets: whole ? [] : assets,
        from_root: whole ? fromRoot : null,
        target,
        mode,
      });
    } catch (err) {
      error = app.describeError(err);
    }
    busy = false;
  }

  async function start() {
    if (!current) return;
    busy = true;
    error = null;
    try {
      current = await app.api.startTransfer(current.id);
      app.followJobs();
    } catch (err) {
      error = app.describeError(err);
    }
    busy = false;
  }

  async function discard() {
    if (!current) return;
    busy = true;
    try {
      await app.api.discardTransfer(current.id);
      current = null;
    } catch (err) {
      error = app.describeError(err);
    }
    busy = false;
  }
</script>

<Dialog bind:this={dialog} title={app.t('transfer.title')}>
  {#if !current}
    <form class="form" onsubmit={plan}>
      <fieldset disabled={busy}>
        <legend>{app.t('transfer.source')}</legend>
        {#if assets.length > 0}
          <label class="choice">
            <input type="radio" name="transfer-source" value={false} bind:group={whole} />
            <span>{app.t('transfer.selected', { count: assets.length })}</span>
          </label>
        {/if}
        <label class="choice">
          <input type="radio" name="transfer-source" value={true} bind:group={whole} />
          <span>{app.t('transfer.everything')}</span>
          <select id="transfer-from" aria-label={app.t('transfer.everything')} bind:value={fromRoot} disabled={!whole}>
            {#each sources as folder (folder.id)}
              <option value={folder.id}>{folder.display_name}</option>
            {/each}
          </select>
        </label>
      </fieldset>
      <label class="field">
        <span>{app.t('transfer.target')}</span>
        <select id="transfer-target" bind:value={target} disabled={busy}>
          {#each app.managedFolders as folder (folder.id)}
            <option value={folder.id}>{folder.display_name} — {folder.location}</option>
          {/each}
        </select>
      </label>
      <fieldset disabled={busy}>
        <legend>{app.t('transfer.mode')}</legend>
        <label class="choice">
          <input type="radio" name="transfer-mode" value="copy" bind:group={mode} />
          <span>{app.t('transfer.copy')}</span>
        </label>
        <label class="choice">
          <input type="radio" name="transfer-mode" value="move" bind:group={mode} />
          <span>{app.t('transfer.move')}</span>
        </label>
        {#if mode === 'move'}<p class="hint">{app.t('transfer.moveHint')}</p>{/if}
      </fieldset>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !target || (whole && !fromRoot)}>
          {app.t('transfer.plan')}
        </button>
        <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
      </div>
    </form>
  {:else}
    {@const s = current.summary}
    <div class="form" role="status" aria-live="polite">
      {#if current.status === 'planned'}
        {#if s.media > 0}
          <p>{app.t('transfer.planned', { media: s.media, bytes: formatBytes(app.locale, s.bytes) })}</p>
        {/if}
        {#if current.message}<p class="hint">{app.t('transfer.interrupted')}</p>{/if}
      {:else if copying}
        <progress max={Math.max(1, job?.discovered ?? s.media)} value={job?.processed ?? 0}></progress>
        <p>{app.t('transfer.running', { processed: job?.processed ?? 0, discovered: job?.discovered ?? s.media })}</p>
      {:else if current.status === 'finished'}
        {#if s.media === 0}
          <p>{app.t('transfer.nothing')}</p>
        {:else}
          <p>{app.t('transfer.done', { committed: s.committed })}</p>
          {#if s.cleaned > 0}<p>{app.t('transfer.cleaned', { count: s.cleaned })}</p>{/if}
          {#if s.kept > 0}<p>{app.t('transfer.kept', { count: s.kept })}</p>{/if}
          {#if s.failed + s.skipped > 0}
            <p class="error-text">{app.t('transfer.problems', { count: s.failed + s.skipped })}</p>
          {/if}
        {/if}
      {/if}
      {#if s.already_there > 0}<p class="hint">{app.t('transfer.alreadyThere', { count: s.already_there })}</p>{/if}
      {#if s.unavailable > 0}<p class="hint">{app.t('transfer.unavailable', { count: s.unavailable })}</p>{/if}
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        {#if current.status === 'planned'}
          <button class="button primary" type="button" disabled={busy} onclick={() => void start()}>
            {current.message ? app.t('transfer.continue') : app.t('transfer.start')}
          </button>
          <button class="button quiet" type="button" disabled={busy} onclick={() => void discard()}>
            {app.t('transfer.discard')}
          </button>
        {:else}
          <button class="button" type="button" onclick={() => dialog.close()}>{app.t('common.close')}</button>
        {/if}
      </div>
    </div>
  {/if}
</Dialog>

<style>
  .form {
    display: grid;
    gap: var(--space-3);
    max-width: 34rem;
  }
  fieldset {
    border: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-2);
  }
  legend {
    font-weight: 600;
    margin-bottom: var(--space-1);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .field {
    display: grid;
    gap: var(--space-1);
  }
  .hint {
    color: var(--muted);
    margin: 0;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
</style>
