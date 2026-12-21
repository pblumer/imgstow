<script lang="ts">
  // An album opened with a share link (ADR 0057): pictures only, read-only.
  import { onMount } from 'svelte';
  import { sharedPictureUrl, sharedVideoUrl } from '../lib/api';
  import type { SharedItem, VideoPreviewState } from '../lib/api-types';
  import { app } from '../lib/state.svelte';

  let items = $state<SharedItem[]>([]);
  let cursor = $state<string | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let open = $state<number | null>(null);
  let video = $state<VideoPreviewState | null>(null);

  const album = $derived(app.sharedAlbum);
  const current = $derived(open === null ? null : (items[open] ?? null));

  async function more() {
    if (loading) return;
    loading = true;
    try {
      const page = await app.api.sharedItems(cursor);
      items = [...items, ...page.items];
      cursor = page.next_cursor ?? null;
      error = null;
    } catch (err) {
      error = app.describeError(err);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    if (album) void more();
  });

  // A video plays from its converted preview, made on first request.
  $effect(() => {
    const item = current;
    video = null;
    if (!item || item.kind !== 'video') return;
    let stop = false;
    const poll = async (start: boolean) => {
      try {
        const state = await app.api.sharedVideo(item.id, start);
        if (stop) return;
        video = state;
        if (state.status === 'queued' || state.status === 'converting') setTimeout(() => void poll(false), 1500);
      } catch (err) {
        if (!stop) error = app.describeError(err);
      }
    };
    void poll(true);
    return () => {
      stop = true;
    };
  });

  function step(delta: number) {
    if (open === null) return;
    const next = open + delta;
    if (next >= 0 && next < items.length) open = next;
  }

  function onKey(event: KeyboardEvent) {
    if (open === null) return;
    if (event.key === 'Escape') open = null;
    else if (event.key === 'ArrowRight') step(1);
    else if (event.key === 'ArrowLeft') step(-1);
    else return;
    event.preventDefault();
  }

  function until(time: string): string {
    return new Date(time).toLocaleDateString(app.locale, { dateStyle: 'medium' });
  }
</script>

<svelte:window onkeydown={onKey} />

<main class="shared">
  {#if !album}
    <div class="center">
      <h1>{app.t('shared.title')}</h1>
      <p role="alert">{app.sharedError ?? app.t('shared.invalid')}</p>
    </div>
  {:else}
    <header>
      <h1>{album.name}</h1>
      <p class="muted">
        {app.tp('shared.count', album.count)} · {app.t('shared.until', { date: until(album.expires_at) })}
      </p>
    </header>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    <ul class="grid" aria-label={album.name}>
      {#each items as item, i (item.id)}
        <li>
          <button
            type="button"
            class="tile"
            aria-label={app.t('shared.open', { day: item.capture_day })}
            onclick={() => (open = i)}
          >
            <img src={sharedPictureUrl(item.id, 'thumbnail', item.edit)} alt="" loading="lazy" />
            {#if item.kind === 'video'}<span class="badge">▶</span>{/if}
          </button>
        </li>
      {/each}
    </ul>
    {#if cursor}
      <button class="button" type="button" disabled={loading} onclick={() => void more()}>{app.t('shared.more')}</button>
    {/if}
  {/if}
</main>

{#if current && album}
  <div class="viewer" role="dialog" aria-modal="true" aria-label={app.t('shared.viewer')}>
    {#if current.kind === 'video' && video?.status === 'ready'}
      <!-- svelte-ignore a11y_media_has_caption -->
      <video src={sharedVideoUrl(current.id)} controls autoplay></video>
    {:else}
      <img src={sharedPictureUrl(current.id, 'preview', current.edit)} alt={app.t('shared.open', { day: current.capture_day })} />
      {#if current.kind === 'video' && video && video.status !== 'ready'}
        <p class="note" role="status">
          {video.status === 'failed' ? app.t('shared.videoFailed') : app.t('shared.videoPreparing')}
        </p>
      {/if}
    {/if}
    <div class="bar">
      <span>{current.capture_day}</span>
      {#if album.show_location && current.gps_latitude != null && current.gps_longitude != null}
        <span>{current.gps_latitude.toFixed(4)}, {current.gps_longitude.toFixed(4)}</span>
      {/if}
      <span class="spacer"></span>
      {#if album.allow_download && current.kind !== 'video'}
        <a class="button" href={sharedPictureUrl(current.id, 'download', current.edit)} download>{app.t('shared.download')}</a>
      {/if}
      <button class="button" type="button" disabled={open === 0} onclick={() => step(-1)}>{app.t('shared.previous')}</button>
      <button class="button" type="button" disabled={open === items.length - 1} onclick={() => step(1)}
        >{app.t('shared.next')}</button
      >
      <button class="button" type="button" onclick={() => (open = null)}>{app.t('common.close')}</button>
    </div>
  </div>
{/if}

<style>
  .shared {
    padding: var(--space-5);
    max-width: 1400px;
    margin: 0 auto;
  }
  .center {
    display: grid;
    place-items: center;
    min-height: 60vh;
    text-align: center;
  }
  header h1 {
    margin: 0;
    font-size: 22px;
  }
  .muted {
    color: var(--muted);
    margin: var(--space-1) 0 var(--space-4);
  }
  .grid {
    list-style: none;
    margin: 0 0 var(--space-4);
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: var(--space-2);
  }
  .tile {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    padding: 0;
    border: 0;
    background: var(--surface-2, #eee);
    cursor: pointer;
    overflow: hidden;
    border-radius: var(--radius-small);
  }
  .tile img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .badge {
    position: absolute;
    right: 6px;
    bottom: 6px;
    color: #fff;
    text-shadow: 0 0 4px #000;
  }
  .viewer {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 92%);
    display: grid;
    grid-template-rows: 1fr auto;
    z-index: 10;
  }
  .viewer img,
  .viewer video {
    max-width: 100%;
    max-height: calc(100vh - 64px);
    margin: auto;
    object-fit: contain;
  }
  .note {
    position: absolute;
    top: var(--space-4);
    left: 0;
    right: 0;
    text-align: center;
    color: #fff;
  }
  .bar {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-2) var(--space-4);
    color: #fff;
  }
  .spacer {
    flex: 1;
  }
</style>
