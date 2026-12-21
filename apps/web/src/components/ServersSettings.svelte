<script lang="ts">
  // Servers the desktop opens in windows of their own (DEP-03, ADR 0059).
  // Shown in the desktop's main window only.
  import { addServer, listServers, openServer, removeServer, type SavedServer } from '../lib/platform';
  import { app } from '../lib/state.svelte';

  let servers = $state<SavedServer[] | null>(null);
  let error = $state<string | null>(null);
  let name = $state('');
  let address = $state('https://');
  let busy = $state<string | null>(null);

  /** Tauri rejects with the command's message. */
  function message(err: unknown): string {
    return typeof err === 'string' ? err : err instanceof Error ? err.message : String(err);
  }

  async function load() {
    try {
      servers = await listServers();
      error = null;
    } catch (err) {
      error = message(err);
    }
  }

  async function run(key: string, action: () => Promise<unknown>): Promise<boolean> {
    busy = key;
    try {
      await action();
      error = null;
      return true;
    } catch (err) {
      error = message(err);
      return false;
    } finally {
      busy = null;
    }
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    const label = name.trim();
    if (await run('add', () => addServer(label, address))) {
      app.showNotice(app.t('servers.added', { name: label }));
      name = '';
      address = 'https://';
    }
    await load();
  }

  async function remove(server: SavedServer) {
    if (await run(server.id, () => removeServer(server.id))) {
      app.showNotice(app.t('servers.removed', { name: server.name }));
    }
    await load();
  }
</script>

<details
  class="section"
  ontoggle={(e) => {
    if (e.currentTarget.open) void load();
  }}
>
  <summary>{app.t('servers.title')}</summary>
  <p class="muted">{app.t('servers.lead')}</p>
  {#if error}<p class="error-text" role="alert">{error}</p>{/if}
  {#if servers && servers.length === 0}
    <p class="muted">{app.t('servers.empty')}</p>
  {:else if servers}
    <ul class="list" aria-label={app.t('servers.title')}>
      {#each servers as server (server.id)}
        <li>
          <div class="who">
            <strong>{server.name}</strong>
            <span class="muted">{server.address}</span>
          </div>
          <div class="actions">
            <button
              class="button"
              type="button"
              disabled={busy !== null}
              onclick={() => void run(server.id, () => openServer(server.id))}
            >
              {busy === server.id ? app.t('servers.opening') : app.t('servers.open')}
            </button>
            <button class="button" type="button" disabled={busy !== null} onclick={() => void remove(server)}>
              {app.t('servers.remove')}
            </button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
  <form class="row" onsubmit={add} aria-labelledby="servers-add-title">
    <h3 id="servers-add-title">{app.t('servers.add')}</h3>
    <div class="field">
      <label for="servers-name">{app.t('servers.name')}</label>
      <input id="servers-name" class="input" bind:value={name} maxlength="60" autocomplete="off" />
    </div>
    <div class="field">
      <label for="servers-address">{app.t('servers.address')}</label>
      <input
        id="servers-address"
        class="input"
        bind:value={address}
        autocomplete="off"
        autocapitalize="none"
        spellcheck="false"
      />
    </div>
    <div>
      <button class="button" type="submit" disabled={busy !== null || !name.trim() || !address.trim()}>
        {busy === 'add' ? app.t('servers.checking') : app.t('servers.add')}
      </button>
    </div>
  </form>
</details>

<style>
  .section summary {
    font-weight: 600;
    cursor: pointer;
  }
  h3 {
    font-size: 14px;
    margin: var(--space-3) 0 var(--space-2);
  }
  .row {
    display: grid;
    gap: var(--space-3);
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
    margin: 0;
  }
  .list {
    list-style: none;
    margin: var(--space-3) 0;
    padding: 0;
    display: grid;
    gap: var(--space-3);
  }
  .list li {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    align-items: center;
    justify-content: space-between;
  }
  .who {
    display: grid;
    min-width: 0;
  }
  .who .muted {
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
