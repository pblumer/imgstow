<script lang="ts">
  // Viewer (LIB-02.5): one medium at a time over the whole window, or two side
  // by side. Zoom and pan, previous/next in the order of the grid, a filmstrip,
  // a slideshow and full screen. Images show the 2048 px preview (the
  // thumbnail first, so there is never an empty frame); videos play the
  // original or a converted preview (VideoPane). A Live or Motion Photo plays
  // its short video over the photo on request (ADR 0045).
  import { motionVideoUrl, previewUrl, thumbnailUrl } from '../lib/api';
  import type { AssetSummary } from '../lib/api-types';
  import { formatCapture } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import { clampZoom, zoomAt, type Zoom } from '../lib/viewer';
  import Icon from './Icon.svelte';
  import VideoPane from './VideoPane.svelte';

  const SLIDE_MS = 4000;
  const STRIP = 7;

  let root = $state<HTMLElement>();
  let stage = $state<HTMLElement>();
  let zoom = $state<Zoom>({ scale: 1, x: 0, y: 0 });
  let slideshow = $state(false);
  /** The photo whose motion is playing, and the Live video when it has one. */
  let moving = $state<{ photo: string; live: AssetSummary | null } | null>(null);
  let motionError = $state<string | null>(null);
  let loaded = $state<Record<string, boolean>>({});
  /** Previews that could not be made (no picture, or its storage is away). */
  let failed = $state<Record<string, boolean>>({});
  let drag: { x: number; y: number; zx: number; zy: number } | null = null;
  let returnFocus: HTMLElement | null = null;

  const v = $derived(app.viewer);
  const single = $derived(v?.kind === 'single' ? v : null);
  const current = $derived<AssetSummary | undefined>(single ? app.assetAt(single.index) : undefined);
  const panes = $derived<AssetSummary[]>(v?.kind === 'compare' ? v.assets : current ? [current] : []);
  const strip = $derived.by(() => {
    if (!single) return [];
    const first = Math.max(0, single.index - STRIP);
    const last = Math.min(app.total - 1, single.index + STRIP);
    return Array.from({ length: last - first + 1 }, (_, i) => first + i);
  });

  // Open: focus the viewer, remember where focus was; closed: give it back.
  $effect(() => {
    if (v && root) {
      returnFocus ??= document.activeElement as HTMLElement | null;
      root.focus({ preventScroll: true });
    }
  });

  // A new medium starts fitted and still.
  $effect(() => {
    void single?.index;
    zoom = { scale: 1, x: 0, y: 0 };
    moving = null;
    motionError = null;
  });

  /** Plays the short video of a Live or Motion Photo over it, or stops it. */
  async function toggleMotion(asset: AssetSummary) {
    if (moving?.photo === asset.id) {
      moving = null;
      return;
    }
    motionError = null;
    if (asset.motion === 'embedded') {
      moving = { photo: asset.id, live: null };
      return;
    }
    try {
      const detail = await app.api.asset(asset.id);
      if (!detail.live_video) return;
      const video = await app.api.asset(detail.live_video);
      if (current?.id === asset.id) moving = { photo: asset.id, live: video };
    } catch (err) {
      motionError = app.describeError(err);
    }
  }

  // Slideshow: next item every few seconds; a playing video sets its own pace.
  $effect(() => {
    if (!slideshow || !single || current?.kind === 'video') return;
    const timer = setTimeout(() => advance(), SLIDE_MS);
    return () => clearTimeout(timer);
  });

  function advance() {
    if (!single) return;
    if (single.index + 1 >= app.total) slideshow = false;
    else app.viewAt(single.index + 1);
  }

  function close() {
    slideshow = false;
    if (document.fullscreenElement) void document.exitFullscreen();
    app.closeViewer();
    const target = returnFocus;
    returnFocus = null;
    target?.focus({ preventScroll: true });
  }

  function toggleFullscreen() {
    if (document.fullscreenElement) void document.exitFullscreen();
    else void root?.requestFullscreen?.().catch(() => {});
  }

  function zoomBy(factor: number, cx?: number, cy?: number) {
    const rect = stage?.getBoundingClientRect();
    if (!rect) return;
    const px = (cx ?? rect.left + rect.width / 2) - rect.left - rect.width / 2;
    const py = (cy ?? rect.top + rect.height / 2) - rect.top - rect.height / 2;
    zoom = zoomAt(zoom, factor, px, py);
  }

  function onKeydown(event: KeyboardEvent) {
    const key = event.key;
    if (key === 'Escape') {
      // Full screen ends by itself on Escape; the viewer closes on the next one.
      if (!document.fullscreenElement) close();
      event.preventDefault();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (single && (key === 'ArrowRight' || key === 'ArrowLeft' || key === 'Home' || key === 'End')) {
      const next =
        key === 'ArrowRight' ? single.index + 1 : key === 'ArrowLeft' ? single.index - 1 : key === 'Home' ? 0 : app.total - 1;
      app.viewAt(next);
    } else if (key === '+' || key === '=') zoomBy(1.5);
    else if (key === '-') zoomBy(1 / 1.5);
    else if (key === '0') zoom = { scale: 1, x: 0, y: 0 };
    else if (key === 'f') toggleFullscreen();
    else if (key === 's' && single) slideshow = !slideshow;
    else if (key === 'm' && current?.motion) void toggleMotion(current);
    else if (key === 'e' && current && app.can('change')) {
      slideshow = false;
      app.openEditor(current);
    }
    else return;
    event.preventDefault();
  }

  function onWheel(event: WheelEvent) {
    event.preventDefault();
    zoomBy(event.deltaY < 0 ? 1.2 : 1 / 1.2, event.clientX, event.clientY);
  }

  // A swipe to the side moves to the next or previous medium (UX-08).
  let swipe: { x: number; y: number } | null = null;

  function onPointerUp(event: PointerEvent) {
    drag = null;
    const start = swipe;
    swipe = null;
    if (!start || !single) return;
    const dx = event.clientX - start.x;
    const dy = event.clientY - start.y;
    if (Math.abs(dx) < 60 || Math.abs(dx) < 1.5 * Math.abs(dy)) return;
    app.viewAt(dx < 0 ? single.index + 1 : single.index - 1);
  }

  function onPointerDown(event: PointerEvent) {
    if (zoom.scale <= 1 && event.pointerType === 'touch') {
      swipe = { x: event.clientX, y: event.clientY };
      return;
    }
    if (zoom.scale <= 1 || event.button !== 0) return;
    drag = { x: event.clientX, y: event.clientY, zx: zoom.x, zy: zoom.y };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent) {
    if (!drag) return;
    zoom = clampZoom({ scale: zoom.scale, x: drag.zx + event.clientX - drag.x, y: drag.zy + event.clientY - drag.y });
  }

  function onDoubleClick(event: MouseEvent) {
    if (zoom.scale > 1) zoom = { scale: 1, x: 0, y: 0 };
    else zoomBy(2.5, event.clientX, event.clientY);
  }

  function label(asset: AssetSummary): string {
    return app.t('grid.item', { name: asset.file_name, date: formatCapture(app.locale, asset.capture_local, 'short') });
  }
</script>

{#if v}
  <div
    class="viewer"
    bind:this={root}
    role="dialog"
    aria-modal="true"
    aria-label={app.t('viewer.title')}
    tabindex="-1"
    onkeydown={onKeydown}
  >
    <header class="bar">
      <div class="title">
        {#if v.kind === 'compare'}
          {app.t('viewer.compare')}
        {:else if current}
          <strong>{current.file_name}</strong>
          <span class="muted">{formatCapture(app.locale, current.capture_local, 'long')}</span>
          <span class="muted">{app.t('viewer.position', { index: single!.index + 1, count: app.total })}</span>
        {/if}
      </div>
      <div class="tools">
        <button class="icon-button" type="button" aria-label={app.t('viewer.zoomOut')} onclick={() => zoomBy(1 / 1.5)}>
          <Icon name="zoom-out" />
        </button>
        <span class="zoom" aria-live="polite">{Math.round(zoom.scale * 100)} %</span>
        <button class="icon-button" type="button" aria-label={app.t('viewer.zoomIn')} onclick={() => zoomBy(1.5)}>
          <Icon name="zoom-in" />
        </button>
        {#if single}
          <button
            class="icon-button"
            type="button"
            aria-label={slideshow ? app.t('viewer.stopSlideshow') : app.t('viewer.slideshow')}
            aria-pressed={slideshow}
            onclick={() => (slideshow = !slideshow)}
          >
            <Icon name={slideshow ? 'pause' : 'play'} />
          </button>
        {/if}
        {#if current?.motion}
          <button class="button" type="button" aria-pressed={moving?.photo === current.id} onclick={() => void toggleMotion(current)}>
            <Icon name={moving?.photo === current.id ? 'pause' : 'play'} size={16} />
            {app.t(moving?.photo === current.id ? 'viewer.motion.stop' : 'viewer.motion.play')}
          </button>
        {/if}
        {#if current}
          <button class="button edit" type="button" disabled={!app.can('change')} onclick={() => app.openEditor(current)}>
            <Icon name="edit" size={16} />
            {app.t('viewer.edit')}
          </button>
        {/if}
        <button class="icon-button" type="button" aria-label={app.t('viewer.fullscreen')} onclick={toggleFullscreen}>
          <Icon name="fullscreen" />
        </button>
        <button class="icon-button" type="button" aria-label={app.t('viewer.close')} onclick={close}>
          <Icon name="close" />
        </button>
      </div>
    </header>

    <div
      class="stage"
      class:split={panes.length === 2}
      class:zoomed={zoom.scale > 1}
      bind:this={stage}
      role="presentation"
      onwheel={onWheel}
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointercancel={() => {
        drag = null;
        swipe = null;
      }}
      ondblclick={onDoubleClick}
    >
      {#each panes as asset (asset.id)}
        <figure class="pane">
          {#if asset.kind === 'video'}
            <VideoPane
              {asset}
              label={label(asset)}
              autoplay={slideshow}
              onended={() => slideshow && advance()}
            />
          {:else if moving?.photo === asset.id && moving.live}
            <VideoPane asset={moving.live} label={app.t('viewer.motion.label', { name: asset.file_name })} autoplay onended={() => (moving = null)} />
          {:else if moving?.photo === asset.id}
            <!-- svelte-ignore a11y_media_has_caption -->
            <video
              class="motion"
              src={motionVideoUrl(asset.id)}
              aria-label={app.t('viewer.motion.label', { name: asset.file_name })}
              autoplay
              playsinline
              controls
              data-motion="embedded"
              onended={() => (moving = null)}
              onerror={() => {
                motionError = app.t('viewer.motion.failed');
                moving = null;
              }}
            ></video>
          {:else if failed[previewUrl(asset.id, asset.edit)]}
            <div class="placeholder" role="img" aria-label={label(asset)}>
              <Icon name="image" size={48} />
              <span>{asset.format.toUpperCase()}</span>
              <span class="small">{asset.available ? app.t('grid.noPreview') : app.t('grid.unavailable')}</span>
            </div>
          {:else}
            <div class="frame" style:transform="translate({zoom.x}px, {zoom.y}px) scale({zoom.scale})">
              <img class="low" src={thumbnailUrl(asset.id, asset.edit)} alt="" draggable="false" />
              <img
                class="high"
                class:ready={loaded[previewUrl(asset.id, asset.edit)]}
                src={previewUrl(asset.id, asset.edit)}
                alt={label(asset)}
                draggable="false"
                onload={() => (loaded = { ...loaded, [previewUrl(asset.id, asset.edit)]: true })}
                onerror={() => (failed = { ...failed, [previewUrl(asset.id, asset.edit)]: true })}
              />
            </div>
          {/if}
          {#if motionError && asset.id === current?.id}<p class="motion-error" role="alert">{motionError}</p>{/if}
          {#if panes.length === 2}<figcaption class="caption">{asset.file_name}</figcaption>{/if}
        </figure>
      {/each}
      {#if single}
        <button
          class="nav prev"
          type="button"
          aria-label={app.t('viewer.previous')}
          disabled={single.index <= 0}
          onclick={() => app.viewAt(single.index - 1)}
        >
          <Icon name="chevron-left" size={28} />
        </button>
        <button
          class="nav next"
          type="button"
          aria-label={app.t('viewer.next')}
          disabled={single.index >= app.total - 1}
          onclick={() => app.viewAt(single.index + 1)}
        >
          <Icon name="chevron-right" size={28} />
        </button>
      {/if}
    </div>

    {#if single}
      <nav class="strip" aria-label={app.t('viewer.filmstrip')}>
        {#each strip as index (index)}
          {@const asset = app.assetAt(index)}
          <button
            type="button"
            class="thumb"
            aria-current={index === single.index ? 'true' : undefined}
            aria-label={asset ? label(asset) : app.t('viewer.loading')}
            onclick={() => app.viewAt(index)}
          >
            {#if asset}<img
                src={thumbnailUrl(asset.id, asset.edit)}
                alt=""
                loading="lazy"
                onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
              />{/if}
          </button>
        {/each}
      </nav>
    {/if}
  </div>
{/if}

<style>
  .placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    width: 100%;
    height: 100%;
    color: #aaa;
  }
  .placeholder .small {
    font-size: 0.875rem;
  }
  .viewer {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    grid-template-rows: auto 1fr auto;
    background: #111;
    color: #eee;
    outline: none;
  }
  .bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
  }
  .title {
    display: flex;
    gap: var(--space-3);
    align-items: baseline;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
  }
  .title strong {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .muted {
    color: #aaa;
    font-size: 13px;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }
  .tools .icon-button {
    color: #eee;
  }
  /* Phones (UX-08): the tools get a row of their own, the close button stays in reach. */
  @media (max-width: 640px) {
    .bar {
      flex-wrap: wrap;
      gap: var(--space-1);
    }
    .title {
      flex: 1 1 100%;
    }
    .title .muted:first-of-type {
      display: none;
    }
    .tools {
      flex: 1 1 100%;
      justify-content: flex-end;
      flex-wrap: wrap;
    }
    .zoom {
      display: none;
    }
  }
  .zoom {
    min-width: 4.5ch;
    text-align: center;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .stage {
    position: relative;
    overflow: hidden;
    display: grid;
    min-height: 0;
    touch-action: none;
  }
  .stage.split {
    grid-template-columns: 1fr 1fr;
    gap: 2px;
  }
  .stage.zoomed {
    cursor: grab;
  }
  .pane {
    position: relative;
    margin: 0;
    overflow: hidden;
    display: grid;
    place-items: center;
    min-height: 0;
  }
  video.motion {
    max-width: 100%;
    max-height: 100%;
    background: #000;
  }
  .motion-error {
    position: absolute;
    left: 50%;
    bottom: var(--space-4);
    transform: translateX(-50%);
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius, 6px);
    background: rgb(0 0 0 / 0.75);
    color: #fff;
  }
  .frame {
    position: relative;
    width: 100%;
    height: 100%;
    transform-origin: center;
  }
  .frame img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
    user-select: none;
  }
  .high {
    opacity: 0;
    transition: opacity 120ms;
  }
  .high.ready {
    opacity: 1;
  }
  .caption {
    position: absolute;
    bottom: var(--space-3);
    left: 50%;
    transform: translateX(-50%);
    background: rgb(0 0 0 / 0.6);
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-small);
    font-size: 13px;
  }
  .nav {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    border: 0;
    background: rgb(0 0 0 / 0.35);
    color: #eee;
    border-radius: 999px;
    width: 44px;
    height: 44px;
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  .nav:disabled {
    opacity: 0.25;
    cursor: default;
  }
  .prev {
    left: var(--space-3);
  }
  .next {
    right: var(--space-3);
  }
  .strip {
    display: flex;
    justify-content: center;
    gap: 4px;
    padding: var(--space-2);
    overflow: hidden;
  }
  .thumb {
    width: 56px;
    height: 56px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: var(--radius-small);
    background: #222;
    cursor: pointer;
    overflow: hidden;
    flex: none;
  }
  .thumb[aria-current='true'] {
    border-color: var(--accent);
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>
