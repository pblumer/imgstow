<script lang="ts">
  import { isDesktopMain, remoteHost } from '../lib/platform';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';
  import Logo from './Logo.svelte';

  let { onSettings }: { onSettings: () => void } = $props();
  // The desktop window signs in by itself; signing out there would lock the user out.
  const canSignOut = !isDesktopMain();
  // Which server this window shows, when it is not this machine (ADR 0059).
  const server = remoteHost(location);
</script>

<header class="bar">
  <button
    class="icon-button menu"
    type="button"
    aria-expanded={app.navOpen}
    aria-controls="sidebar"
    aria-label={app.t('top.menu')}
    title={app.t('top.menu')}
    onclick={() => (app.navOpen = !app.navOpen)}
  >
    <Icon name="menu" />
  </button>
  <div class="brand"><Logo /> <span class="brand-name">imgstow</span></div>
  {#if server}
    <span class="server" title={app.t('top.server', { host: server })}>{server}</span>
  {/if}
  {#if app.libraries.length > 1}
    <label class="visually-hidden" for="library-select">{app.t('top.library')}</label>
    <select
      id="library-select"
      class="input library"
      value={app.libraryId}
      onchange={(e) => void app.openLibrary(e.currentTarget.value)}
    >
      {#each app.libraries as library (library.id)}
        <option value={library.id}>{library.name}</option>
      {/each}
    </select>
  {:else if app.library}
    <span class="library-name">{app.library.name}</span>
  {/if}
  {#if app.library?.role}
    <span class="role" title={app.t('members.yourRole')}>{app.t(`role.${app.library.role}`)}</span>
  {/if}
  <div class="spacer"></div>
  <button
    class="icon-button"
    type="button"
    aria-pressed={app.detailsVisible}
    aria-label={app.t('top.details')}
    title={app.t('top.details')}
    onclick={() => app.toggleDetails()}
  >
    <Icon name="panel" />
  </button>
  <button class="icon-button" type="button" aria-label={app.t('top.settings')} title={app.t('top.settings')} onclick={onSettings}>
    <Icon name="settings" />
  </button>
  {#if app.user}
    <span class="who" title={app.t('top.account', { name: app.user.display_name })}>{app.user.display_name}</span>
  {/if}
  {#if canSignOut}
    <button
      class="icon-button"
      type="button"
      aria-label={app.t('top.signOut')}
      title={app.t('top.signOut')}
      onclick={() => void app.signOut()}
    >
      <Icon name="logout" />
    </button>
  {/if}
</header>

<style>
  .server {
    font-size: 12px;
    font-weight: 600;
    color: var(--on-accent);
    background: var(--accent);
    border-radius: 999px;
    padding: 1px var(--space-2);
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .role {
    color: var(--muted);
    font-size: 12px;
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px var(--space-2);
  }
  .who {
    font-size: 13px;
    color: var(--muted);
    max-width: 160px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar {
    height: var(--bar-height);
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 0 var(--space-3) 0 var(--space-4);
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-weight: 600;
    font-size: 16px;
    margin-right: var(--space-3);
  }
  .library {
    width: auto;
    min-width: 180px;
  }
  .library-name {
    color: var(--muted);
  }
  .spacer {
    flex: 1;
  }
  .menu {
    display: none;
  }
  /* Phones (UX-08): a menu for the sidebar, only what is needed in the bar. */
  @media (max-width: 640px) {
    .bar {
      gap: var(--space-2);
      padding: 0 var(--space-2);
    }
    .menu {
      display: inline-grid;
    }
    .brand {
      margin-right: 0;
    }
    .brand-name,
    .role,
    .who {
      display: none;
    }
    .library {
      min-width: 0;
      max-width: 42vw;
    }
    .server {
      max-width: 30vw;
    }
  }
</style>
