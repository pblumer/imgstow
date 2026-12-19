<script lang="ts">
  // Presets in the editor (EDIT-01, ADR 0037): apply one to the photo, save
  // the current look, share presets as JSON files. A preset keeps the look
  // only; crop and rotation stay with each photo.
  import type { EditRecipe } from '../lib/api-types';
  import { presetFileName, withLook, type FullRecipe } from '../lib/recipe';
  import { app } from '../lib/state.svelte';

  let { draft, onapply }: { draft: FullRecipe; onapply: (next: FullRecipe) => void } = $props();

  let chosen = $state('');
  let naming = $state(false);
  let name = $state('');
  let confirmDelete = $state(false);
  let busy = $state(false);
  let fileInput = $state<HTMLInputElement>();
  let select = $state<HTMLSelectElement>();

  const preset = $derived(app.presets.find((p) => p.id === chosen));

  $effect(() => {
    void app.loadPresets();
  });

  function choose(id: string) {
    chosen = id;
    confirmDelete = false;
  }

  function apply() {
    if (preset) onapply(withLook(draft, preset.recipe));
  }

  /** One action at a time; buttons stay enabled so the focus never gets lost. */
  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    try {
      await action();
    } catch (err) {
      app.showNotice(app.describeError(err));
    } finally {
      busy = false;
    }
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const wanted = name.trim();
    if (!wanted) return;
    void run(async () => {
      const created = await app.api.createEditPreset(wanted, draft as EditRecipe);
      await app.loadPresets();
      chosen = created.id;
      naming = false;
      name = '';
      app.showNotice(app.t('presets.saved', { name: created.name }));
    });
  }

  function remove() {
    const target = preset;
    if (!target) return;
    if (!confirmDelete) {
      confirmDelete = true;
      return;
    }
    confirmDelete = false;
    // The button is disabled once nothing is chosen: keep the focus in the editor.
    select?.focus();
    void run(async () => {
      await app.api.deleteEditPreset(target.id, target.revision);
      chosen = '';
      await app.loadPresets();
    });
  }

  function download() {
    const target = preset;
    if (!target) return;
    void run(async () => {
      const file = await app.api.exportEditPreset(target.id);
      const url = URL.createObjectURL(new Blob([JSON.stringify(file, null, 2)], { type: 'application/json' }));
      const link = document.createElement('a');
      link.href = url;
      link.download = presetFileName(target.name);
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    });
  }

  function upload(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    void run(async () => {
      let parsed: unknown;
      try {
        parsed = JSON.parse(await file.text());
      } catch {
        app.showNotice(app.t('presets.notAFile', { name: file.name }));
        return;
      }
      const created = await app.api.importEditPreset(parsed);
      await app.loadPresets();
      chosen = created.id;
      app.showNotice(app.t('presets.imported', { name: created.name }));
    });
  }
</script>

<section class="presets" aria-label={app.t('presets.title')}>
  <label class="field">
    <span>{app.t('presets.title')}</span>
    <select bind:this={select} value={chosen} onchange={(e) => choose(e.currentTarget.value)}>
      <option value="">{app.presets.length === 0 ? app.t('presets.none') : app.t('presets.choose')}</option>
      {#each app.presets as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
    </select>
  </label>
  <div class="row">
    <button class="button" type="button" disabled={!preset} onclick={apply}>{app.t('presets.apply')}</button>
    <button class="button" type="button" onclick={() => (naming = !naming)}>{app.t('presets.save')}</button>
  </div>
  {#if naming}
    <form class="row" onsubmit={save}>
      <input type="text" maxlength="80" aria-label={app.t('presets.name')} placeholder={app.t('presets.name')} bind:value={name} />
      <button class="button primary" type="submit" disabled={!name.trim()}>{app.t('presets.saveConfirm')}</button>
    </form>
  {/if}
  <div class="row">
    <button class="button" type="button" disabled={!preset} onclick={download}>{app.t('presets.export')}</button>
    <button class="button" type="button" onclick={() => fileInput?.click()}>{app.t('presets.import')}</button>
    <button class="button" type="button" disabled={!preset} onclick={remove}>
      {confirmDelete ? app.t('editor.deleteConfirm') : app.t('presets.delete')}
    </button>
    <input
      bind:this={fileInput}
      class="file"
      type="file"
      accept=".json,application/json"
      aria-label={app.t('presets.importFile')}
      onchange={upload}
    />
  </div>
  <p class="muted">{app.t('presets.hint')}</p>
</section>

<style>
  .presets {
    display: grid;
    gap: var(--space-2);
  }
  .field {
    display: grid;
    gap: 4px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    flex-wrap: wrap;
  }
  .row input[type='text'] {
    flex: 1;
    min-width: 8rem;
  }
  .file {
    display: none;
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
    margin: 0;
  }
</style>
