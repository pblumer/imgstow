<script lang="ts">
  // Confirmation of large changes (count and effect first) and the choice
  // after a conflict (media changed elsewhere meanwhile).
  import { describeChange } from '../lib/describe';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';

  let confirm: Dialog;
  let conflict: Dialog;

  $effect(() => {
    if (app.pendingChange) confirm.open();
  });
  $effect(() => {
    if (app.conflict) conflict.open();
  });
</script>

<Dialog
  bind:this={confirm}
  title={app.tp('confirm.title', app.pendingChange?.items.length ?? 0)}
  onclose={() => (app.pendingChange = null)}
>
  {#if app.pendingChange}
    <ul>
      {#each describeChange(app, app.pendingChange.change) as line (line)}
        <li>{line}</li>
      {/each}
    </ul>
    <p class="note">{app.t('confirm.note')}</p>
    <div class="actions">
      <button class="button" type="button" onclick={() => confirm.close()}>{app.t('common.cancel')}</button>
      <button
        class="button primary"
        type="button"
        onclick={() => {
          const run = app.confirmPending();
          confirm.close();
          void run;
        }}>{app.t('confirm.apply')}</button
      >
    </div>
  {/if}
</Dialog>

<Dialog bind:this={conflict} title={app.t('conflict.title')} onclose={() => (app.conflict = null)}>
  {#if app.conflict}
    <p>{app.tp('conflict.text', app.conflict.items.length)}</p>
    <ul>
      {#each describeChange(app, app.conflict.change) as line (line)}
        <li>{line}</li>
      {/each}
    </ul>
    <div class="actions">
      <button class="button" type="button" onclick={() => conflict.close()}>{app.t('conflict.keep')}</button>
      <button
        class="button primary"
        type="button"
        onclick={() => {
          const run = app.applyDespiteConflict();
          conflict.close();
          void run;
        }}>{app.t('conflict.apply')}</button
      >
    </div>
  {/if}
</Dialog>

<style>
  ul {
    margin: 0;
    padding-left: var(--space-5);
  }
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 12.5px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>
