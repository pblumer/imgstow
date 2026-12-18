<script lang="ts">
  import { app } from '../lib/state.svelte';
  import { canPickFolder, pickFolder } from '../lib/platform';

  let {
    value = $bindable(''),
    id,
    label,
    hint,
  }: { value: string; id: string; label?: string; hint?: string } = $props();

  const native = canPickFolder();
  const roots = $derived(app.system?.folder_policy === 'allow_list' ? app.system.media_roots : []);

  async function choose() {
    try {
      const path = await pickFolder();
      if (path) value = path;
    } catch (err) {
      app.error = app.describeError(err);
    }
  }
</script>

<div class="field">
  <label for={id}>{label ?? app.t('folder.label')}</label>
  <div class="row">
    <input
      {id}
      class="input"
      bind:value
      autocomplete="off"
      spellcheck="false"
      aria-describedby="{id}-hint"
      placeholder={roots[0] ?? ''}
    />
    {#if native}
      <button type="button" class="button" onclick={choose}>{app.t('folder.choose')}</button>
    {/if}
  </div>
  <span class="hint" id="{id}-hint">
    {hint ? `${hint} ` : ''}{roots.length > 0
      ? app.t('folder.hintServer', { roots: roots.join(', ') })
      : app.t('folder.hintLocal')}
  </span>
</div>

<style>
  .row {
    display: flex;
    gap: var(--space-2);
  }
</style>
