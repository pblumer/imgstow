<script lang="ts">
  // Applies an edit preset to the selected photos (EDIT-01, ADR 0037). It runs
  // as a job; each photo keeps its crop and rotation and gets a new revision
  // that can be undone on its own. Originals are never touched.
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';

  let dialog: Dialog;
  let assets = $state.raw<string[]>([]);
  let chosen = $state('');
  let busy = $state(false);

  $effect(() => {
    const wanted = app.presetTargets;
    if (!wanted) return;
    app.presetTargets = null;
    assets = wanted;
    dialog.open();
    void app.loadPresets().then(() => {
      if (!app.presets.some((p) => p.id === chosen)) chosen = app.presets[0]?.id ?? '';
    });
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    if (!chosen || assets.length === 0) return;
    busy = true;
    try {
      if (await app.applyPreset(chosen, assets)) dialog.close();
    } finally {
      busy = false;
    }
  }
</script>

<Dialog bind:this={dialog} title={app.tp('applyPreset.title', assets.length)}>
  <form onsubmit={start}>
    <p>{app.t('applyPreset.intro')}</p>
    {#if app.presets.length === 0}
      <p class="muted">{app.t('applyPreset.none')}</p>
    {:else}
      <label class="field">
        <span>{app.t('presets.title')}</span>
        <select bind:value={chosen}>
          {#each app.presets as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        </select>
      </label>
    {/if}
    <div class="actions">
      <button class="button" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
      <button class="button primary" type="submit" disabled={busy || !chosen}>{app.t('applyPreset.start')}</button>
    </div>
  </form>
</Dialog>

<style>
  form {
    display: grid;
    gap: var(--space-3);
  }
  p {
    margin: 0;
  }
  .field {
    display: grid;
    gap: 4px;
    justify-items: start;
  }
  .muted {
    color: var(--muted);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>
