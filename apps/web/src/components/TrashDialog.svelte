<script lang="ts">
  // Confirmation of trash actions: what happens, to how many media, and what
  // happens to their files (only copies in managed folders can be deleted).
  import type { PurgePreview } from '../lib/api-types';
  import { formatBytes } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';

  let dialog: Dialog;
  const action = $derived(app.trashAction);
  const days = $derived(app.library?.trash_retention_days ?? 30);
  const count = $derived(!action ? 0 : action.kind === 'empty' ? action.count : action.ids.length);
  const title = $derived(
    !action
      ? ''
      : action.kind === 'trash'
        ? app.tp('trash.confirmMoveTitle', count)
        : action.kind === 'purge'
          ? app.tp('trash.confirmPurgeTitle', count)
          : app.tp('trash.confirmEmptyTitle', count),
  );

  let preview = $state<PurgePreview | null>(null);
  let deleteFiles = $state(false);

  $effect(() => {
    const pending = app.trashAction;
    if (!pending) return;
    preview = null;
    deleteFiles = false;
    dialog.open();
    void app.purgePreview(pending).then((p) => {
      if (app.trashAction === pending) preview = p;
    });
  });
</script>

<Dialog bind:this={dialog} {title} onclose={() => (app.trashAction = null)}>
  {#if action}
    <p>
      {action.kind === 'trash'
        ? app.t('trash.confirmMove', { days })
        : deleteFiles
          ? app.t('trash.confirmPurgeWithFiles')
          : app.t('trash.confirmPurge')}
    </p>
    {#if action.kind !== 'trash' && preview && preview.managed_files > 0}
      <label class="choice">
        <input type="checkbox" bind:checked={deleteFiles} />
        <span
          >{app.tp('trash.deleteFiles', preview.managed_files, {
            size: formatBytes(app.locale, preview.managed_bytes),
          })}</span
        >
      </label>
      {#if preview.referenced_files > 0}
        <p class="note">{app.tp('trash.referencedStay', preview.referenced_files)}</p>
      {/if}
    {/if}
    <div class="actions">
      <button class="button" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
      <button
        class="button {action.kind === 'trash' ? 'primary' : 'danger'}"
        type="button"
        onclick={() => {
          const run = app.confirmTrash(deleteFiles);
          dialog.close();
          void run;
        }}
        >{action.kind === 'trash'
          ? app.t('trash.move')
          : action.kind === 'purge'
            ? app.t('trash.purge')
            : app.t('trash.empty')}</button
      >
    </div>
  {/if}
</Dialog>

<style>
  p {
    margin: 0;
    max-width: 52ch;
  }
  .choice {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    max-width: 52ch;
  }
  .choice input {
    margin-top: 3px;
  }
  .note {
    color: var(--muted);
    font-size: 13px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
  .danger {
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
  }
</style>
