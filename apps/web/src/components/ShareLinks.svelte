<script lang="ts">
  // Read-only links to an album for people without an account (ADR 0057).
  // Library administrators only; the token is shown once, after creating.
  import { shareUrl } from '../lib/api';
  import type { Album, ShareLink } from '../lib/api-types';
  import { app } from '../lib/state.svelte';

  let { album }: { album: Album } = $props();

  let links = $state<ShareLink[] | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let days = $state(30);
  let allowDownload = $state(false);
  let showLocation = $state(false);
  /** The address of the link just made; shown only now. */
  let fresh = $state<string | null>(null);

  async function load() {
    try {
      links = await app.api.shareLinks(album.id);
      error = null;
    } catch (err) {
      error = app.describeError(err);
    }
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    try {
      const made = await app.api.createShareLink(album.id, {
        expires_in_days: days,
        allow_download: allowDownload,
        show_location: showLocation,
      });
      fresh = shareUrl(location.origin, made.token);
      error = null;
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
    await load();
  }

  async function revoke(link: ShareLink) {
    busy = true;
    try {
      await app.api.revokeShareLink(link.id);
      error = null;
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
    await load();
  }

  async function copy() {
    if (!fresh) return;
    try {
      await navigator.clipboard.writeText(fresh);
      app.showNotice(app.t('share.copied'));
    } catch {
      // The address stays selectable in the field.
    }
  }

  function when(time: string): string {
    return new Date(time).toLocaleDateString(app.locale, { dateStyle: 'medium' });
  }

  function status(link: ShareLink): string {
    if (link.revoked_at) return app.t('share.revoked');
    if (new Date(link.expires_at) <= new Date()) return app.t('share.expired');
    return app.t('share.until', { date: when(link.expires_at) });
  }

  const active = (link: ShareLink) => !link.revoked_at && new Date(link.expires_at) > new Date();
</script>

<details
  class="share"
  ontoggle={(e) => {
    if (e.currentTarget.open) void load();
  }}
>
  <summary>{app.t('share.title')}</summary>
  <p class="hint">{app.t('share.lead')}</p>
  {#if error}<p class="error-text" role="alert">{error}</p>{/if}
  {#if fresh}
    <div class="fresh" role="status">
      <label for="share-fresh">{app.t('share.address')}</label>
      <input id="share-fresh" readonly value={fresh} onfocus={(e) => e.currentTarget.select()} />
      <button class="button small" type="button" onclick={() => void copy()}>{app.t('share.copy')}</button>
      <p class="hint">{app.t('share.once')}</p>
    </div>
  {/if}
  <form class="new" onsubmit={create} aria-labelledby="share-new-title">
    <h3 id="share-new-title">{app.t('share.create')}</h3>
    <label class="field">
      <span>{app.t('share.days')}</span>
      <input type="number" min="1" max="365" bind:value={days} required />
    </label>
    <label class="choice"><input type="checkbox" bind:checked={allowDownload} /> {app.t('share.allowDownload')}</label>
    <label class="choice"><input type="checkbox" bind:checked={showLocation} /> {app.t('share.showLocation')}</label>
    <div>
      <button class="button" type="submit" disabled={busy || !(days >= 1 && days <= 365)}>{app.t('share.create')}</button>
    </div>
  </form>
  {#if links && links.length > 0}
    <ul class="links" aria-label={app.t('share.title')}>
      {#each links as link (link.id)}
        <li>
          <span>
            {status(link)}
            {#if link.allow_download} · {app.t('share.downloads')}{/if}
            {#if link.show_location} · {app.t('share.locations')}{/if}
          </span>
          {#if active(link)}
            <button class="button small" type="button" disabled={busy} onclick={() => void revoke(link)}>
              {app.t('share.revoke')}
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</details>

<style>
  .share summary {
    font-weight: 600;
    cursor: pointer;
  }
  .hint {
    color: var(--muted);
    font-size: 12.5px;
    margin: var(--space-2) 0;
  }
  h3 {
    font-size: 13px;
    margin: var(--space-2) 0;
  }
  .new,
  .fresh {
    display: grid;
    gap: var(--space-2);
  }
  .field {
    display: grid;
    gap: var(--space-1);
  }
  .field span,
  .fresh label {
    color: var(--muted);
    font-size: 12.5px;
  }
  input[type='number'],
  .fresh input {
    min-height: 30px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: var(--surface);
    color: var(--text);
    font: inherit;
  }
  .choice {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
  }
  .links {
    list-style: none;
    margin: var(--space-3) 0 0;
    padding: 0;
    display: grid;
    gap: var(--space-2);
    font-size: 13px;
  }
  .links li {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    justify-content: space-between;
  }
</style>
