<script lang="ts">
  // Choice of the map's background (LIB-02.6, ADR 0040). Offline is the
  // default; choosing a provider is the consent to load its tiles.
  import { onMount } from 'svelte';
  import type { MapTiles } from '../lib/api-types';
  import { app } from '../lib/state.svelte';

  type Provider = MapTiles['provider'];
  const providers: Provider[] = ['offline', 'openstreetmap', 'swisstopo', 'custom'];

  let url = $state('');
  let credit = $state('');
  let chosen = $state<Provider | null>(null);
  let error = $state<string | null>(null);
  let saved = $state(false);

  const current = $derived(app.mapSettings?.tiles);
  const provider = $derived(chosen ?? current?.provider ?? 'offline');

  onMount(() => {
    void app.loadMapSettings().then(() => {
      const tiles = app.mapSettings?.tiles;
      if (tiles?.provider === 'custom') {
        url = tiles.url_template;
        credit = tiles.attribution;
      }
    });
  });

  async function save(tiles: MapTiles) {
    error = null;
    saved = false;
    try {
      await app.setMapTiles(tiles);
      chosen = null;
      saved = true;
    } catch (err) {
      error = app.describeError(err);
    }
  }

  function choose(next: Provider) {
    chosen = next;
    if (next !== 'custom') void save({ provider: next } as MapTiles);
  }
</script>

<fieldset class="tiles">
  <legend>{app.t('settings.map')}</legend>
  {#each providers as p (p)}
    <label class="choice">
      <input type="radio" name="map-tiles" value={p} checked={provider === p} onchange={() => choose(p)} />
      {app.t(`settings.map.${p}`)}
    </label>
  {/each}
  {#if provider === 'custom'}
    <div class="custom">
      <label>
        {app.t('settings.map.url')}
        <input class="input" type="url" bind:value={url} placeholder="https://…/{'{z}'}/{'{x}'}/{'{y}'}.png" />
      </label>
      <label>
        {app.t('settings.map.credit')}
        <input class="input" type="text" bind:value={credit} placeholder="© …" />
      </label>
      <button
        class="button"
        type="button"
        disabled={!url.trim() || !credit.trim()}
        onclick={() => void save({ provider: 'custom', url_template: url.trim(), attribution: credit.trim() })}
        >{app.t('settings.map.save')}</button
      >
    </div>
  {/if}
  <p class="note">{app.t(provider === 'offline' ? 'settings.map.noteOffline' : 'settings.map.noteOnline')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if saved}
    <p class="note" role="status">
      {app.t(app.mapNeedsReload ? 'settings.map.savedReload' : 'settings.map.saved')}
      {#if app.mapNeedsReload}
        <button class="link" type="button" onclick={() => location.reload()}>{app.t('map.reload')}</button>
      {/if}
    </p>
  {/if}
</fieldset>

<style>
  .tiles {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    gap: var(--space-2) var(--space-4);
    flex-wrap: wrap;
  }
  legend {
    font-weight: 600;
    margin-bottom: var(--space-2);
    padding: 0;
  }
  .choice {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
  }
  .custom {
    display: grid;
    gap: var(--space-2);
    width: 100%;
  }
  .custom label {
    display: grid;
    gap: 2px;
  }
  .note {
    width: 100%;
    margin: 0;
    color: var(--muted);
    font-size: 12.5px;
  }
  .link {
    border: none;
    background: none;
    padding: 0;
    font: inherit;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
  }
  .error {
    width: 100%;
    margin: 0;
    color: var(--danger);
  }
</style>
