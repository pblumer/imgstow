<script lang="ts">
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import FolderField from './FolderField.svelte';

  let dialog: Dialog;
  let path = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  export function open() {
    path = '';
    error = null;
    dialog.open();
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = await app.addFolder(path);
    busy = false;
    if (!error) dialog.close();
  }
</script>

<Dialog bind:this={dialog} title={app.t('folder.addTitle')}>
  <form onsubmit={submit} class="form">
    <FolderField id="add-folder-path" bind:value={path} />
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    <div class="actions">
      <button class="button primary" type="submit" disabled={busy || !path.trim()}>{app.t('folder.addSubmit')}</button>
      <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
    </div>
  </form>
</Dialog>

<style>
  .form {
    display: grid;
    gap: var(--space-4);
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
</style>
