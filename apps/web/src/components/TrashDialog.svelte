<script lang="ts">
  // Confirmation of trash actions: what happens, to how many media, and that
  // files in the folders stay untouched.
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

  $effect(() => {
    if (app.trashAction) dialog.open();
  });
</script>

<Dialog bind:this={dialog} {title} onclose={() => (app.trashAction = null)}>
  {#if action}
    <p>
      {action.kind === 'trash' ? app.t('trash.confirmMove', { days }) : app.t('trash.confirmPurge')}
    </p>
    <div class="actions">
      <button class="button" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
      <button
        class="button {action.kind === 'trash' ? 'primary' : 'danger'}"
        type="button"
        onclick={() => {
          const run = app.confirmTrash();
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
