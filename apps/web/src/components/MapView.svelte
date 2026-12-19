<script lang="ts">
  // Map of the library (LIB-02.6, ADR 0040). Media with a position appear as
  // markers, grouped for the zoom level; a marker opens the media of that place
  // as a timeline. Offline (the default) the map draws the world's outline
  // built into imgstow; tiles from the internet only after the user chose a
  // provider in the settings. Positions never leave imgstow: the browser asks
  // the provider for the tiles of the visible area only.
  import { onMount } from 'svelte';
  import type { MapCluster, MapView as MapData } from '../lib/api-types';
  import { thumbnailUrl } from '../lib/api';
  import { fit, landPath, project, tileUrl, unproject, viewArea, visibleTiles, wrapLongitude, clampLatitude, type LatLon } from '../lib/geo';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let { onSettings }: { onSettings: () => void } = $props();

  const PAN_STEP = 120;

  let width = $state(0);
  let height = $state(0);
  let center = $state<LatLon>({ lat: 30, lon: 0 });
  let zoom = $state(1);
  let data = $state.raw<MapData | null>(null);
  let land = $state.raw<readonly (readonly number[])[]>([]);
  let fitted = false;
  let request = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let drag = $state<{ x: number; y: number; center: LatLon; moved: boolean } | null>(null);

  const settings = $derived(app.mapSettings);
  const template = $derived(app.mapTemplate);
  const maxZoom = $derived(settings?.max_zoom ?? 12);
  const tiles = $derived(template && width > 0 ? visibleTiles(center, zoom, width, height) : []);
  const outline = $derived(!template && land.length > 0 && width > 0 ? landPath(land, center, zoom, width, height) : '');
  const origin = $derived.by(() => {
    const c = project(center, zoom);
    return { x: c.x - width / 2, y: c.y - height / 2 };
  });
  const credit = $derived.by(() => {
    if (!template) return { text: app.t('map.outlineCredit'), href: 'https://www.naturalearthdata.com' };
    switch (settings?.tiles.provider) {
      case 'openstreetmap':
        return { text: settings.attribution ?? '', href: 'https://www.openstreetmap.org/copyright' };
      case 'swisstopo':
        return { text: settings.attribution ?? '', href: 'https://www.swisstopo.admin.ch/en/home.html' };
      case 'custom':
        return { text: settings.attribution ?? '', href: null };
      default:
        return { text: app.t('map.outlineCredit'), href: 'https://www.naturalearthdata.com' };
    }
  });

  onMount(() => {
    void app.loadMapSettings();
    // The outline is a separate chunk, loaded with the map only.
    void import('../lib/world-land').then((m) => (land = m.LAND));
    return () => {
      if (timer) clearTimeout(timer);
    };
  });

  // Reload the markers when the view or the filters change (after a pause).
  $effect(() => {
    const key = JSON.stringify([app.libraryId, app.query, center, zoom, width, height]);
    if (width === 0 || height === 0 || !key) return;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => void load(), 200);
  });

  async function load() {
    const library = app.libraryId;
    if (!library || width === 0) return;
    const id = ++request;
    try {
      const result = await app.api.map(library, app.query, viewArea(center, zoom, width, height), zoom);
      if (id !== request) return;
      data = result;
      if (!fitted) {
        fitted = true;
        const view = fit(
          result.clusters.map((c) => ({ lat: c.latitude, lon: c.longitude })),
          width,
          height,
          Math.min(maxZoom, 14),
        );
        if (view.zoom !== zoom || view.center.lat !== center.lat) {
          center = view.center;
          zoom = view.zoom;
        }
      }
    } catch (err) {
      if (id === request) app.error = app.describeError(err);
    }
  }

  function position(cluster: MapCluster): { left: number; top: number } {
    const p = project({ lat: cluster.latitude, lon: cluster.longitude }, zoom);
    // The copy of the world nearest to the centre.
    const size = 256 * 2 ** zoom;
    let x = p.x - origin.x;
    while (x < -size / 2) x += size;
    while (x > width + size / 2) x -= size;
    return { left: x, top: p.y - origin.y };
  }

  function setZoom(next: number, around?: { x: number; y: number }) {
    const target = Math.max(0, Math.min(maxZoom, next));
    if (target === zoom) return;
    if (around) {
      // Keep the point under the cursor where it is.
      const before = unproject({ x: origin.x + around.x, y: origin.y + around.y }, zoom);
      const after = project(before, target);
      const c = { x: after.x - around.x + width / 2, y: after.y - around.y + height / 2 };
      center = normalise(unproject(c, target));
    }
    zoom = target;
  }

  function normalise(p: LatLon): LatLon {
    return { lat: clampLatitude(p.lat), lon: wrapLongitude(p.lon) };
  }

  function pan(dx: number, dy: number) {
    const c = project(center, zoom);
    center = normalise(unproject({ x: c.x + dx, y: c.y + dy }, zoom));
  }

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    drag = { x: e.clientX, y: e.clientY, center, moved: false };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (!drag) return;
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) drag.moved = true;
    const c = project(drag.center, zoom);
    center = normalise(unproject({ x: c.x - dx, y: c.y - dy }, zoom));
  }

  function onPointerUp() {
    drag = null;
  }

  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setZoom(zoom + (e.deltaY < 0 ? 1 : -1), { x: e.clientX - box.left, y: e.clientY - box.top });
  }

  function onKey(e: KeyboardEvent) {
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-PAN_STEP, 0],
      ArrowRight: [PAN_STEP, 0],
      ArrowUp: [0, -PAN_STEP],
      ArrowDown: [0, PAN_STEP],
    };
    const move = moves[e.key];
    if (move) {
      e.preventDefault();
      pan(move[0], move[1]);
    } else if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      setZoom(zoom + 1);
    } else if (e.key === '-') {
      e.preventDefault();
      setZoom(zoom - 1);
    }
  }

  function label(cluster: MapCluster): string {
    return app.tp('map.marker', cluster.count, {
      place: `${cluster.latitude.toFixed(3)}, ${cluster.longitude.toFixed(3)}`,
    });
  }
</script>

<div class="wrap">
  <!-- The map is a widget of its own: it pans with the arrow keys and zooms
       with + and -, and its markers are buttons. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="map"
    class:offline={!template}
    class:dragging={drag?.moved}
    bind:clientWidth={width}
    bind:clientHeight={height}
    role="application"
    aria-label={app.t('map.label')}
    aria-roledescription={app.t('map.roledescription')}
    tabindex="0"
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerUp}
    onwheel={onWheel}
    onkeydown={onKey}
  >
    {#each tiles as tile (tile.key)}
      <img
        class="tile"
        src={tileUrl(template ?? '', tile)}
        alt=""
        draggable="false"
        referrerpolicy="origin"
        style:left="{tile.left}px"
        style:top="{tile.top}px"
      />
    {/each}
    {#if outline}
      <svg class="outline" {width} {height} aria-hidden="true">
        <path d={outline} fill-rule="evenodd" />
      </svg>
    {/if}
    {#each data?.clusters ?? [] as cluster (cluster.area)}
      {@const at = position(cluster)}
      <button
        class="marker"
        type="button"
        style:left="{at.left}px"
        style:top="{at.top}px"
        aria-label={label(cluster)}
        title={label(cluster)}
        onpointerdown={(e) => e.stopPropagation()}
        onclick={() => void app.showPlace(cluster.area)}
      >
        <img src={thumbnailUrl(cluster.asset, cluster.edit)} alt="" draggable="false" loading="lazy" />
        {#if cluster.count > 1}<span class="count">{cluster.count}</span>{/if}
      </button>
    {/each}
    <div class="controls">
      <button class="icon-button" type="button" aria-label={app.t('map.zoomIn')} title={app.t('map.zoomIn')} disabled={zoom >= maxZoom} onclick={() => setZoom(zoom + 1)}>
        <Icon name="plus" size={16} />
      </button>
      <button class="icon-button" type="button" aria-label={app.t('map.zoomOut')} title={app.t('map.zoomOut')} disabled={zoom <= 0} onclick={() => setZoom(zoom - 1)}>
        <Icon name="minus" size={16} />
      </button>
    </div>
    <p class="credit">
      {#if credit.href}<a href={credit.href} target="_blank" rel="noopener noreferrer">{credit.text}</a>{:else}{credit.text}{/if}
    </p>
  </div>
  <div class="footer">
    {#if data}
      <span role="status">{app.tp('map.located', data.located, { unlocated: data.unlocated })}</span>
    {/if}
    {#if app.mapNeedsReload}
      <span class="hint">{app.t('map.reloadHint')}</span>
      <button class="link" type="button" onclick={() => location.reload()}>{app.t('map.reload')}</button>
    {:else if settings && !template}
      <span class="hint">{app.t('map.offlineHint')}</span>
      <button class="link" type="button" onclick={onSettings}>{app.t('map.chooseTiles')}</button>
    {/if}
  </div>
</div>

<style>
  .wrap {
    display: grid;
    grid-template-rows: 1fr auto;
    height: 100%;
    min-height: 0;
  }
  .map {
    position: relative;
    overflow: hidden;
    background: #cfe0ea;
    cursor: grab;
    touch-action: none;
    user-select: none;
    min-height: 240px;
  }
  .map.offline {
    background: color-mix(in srgb, var(--accent) 12%, var(--surface));
  }
  .map.dragging {
    cursor: grabbing;
  }
  .map:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .tile {
    position: absolute;
    width: 256px;
    height: 256px;
    pointer-events: none;
  }
  .outline {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .outline path {
    fill: var(--bg);
    stroke: var(--border);
    stroke-width: 0.8;
  }
  .marker {
    position: absolute;
    transform: translate(-50%, -50%);
    width: 44px;
    height: 44px;
    padding: 0;
    border: 2px solid #fff;
    border-radius: 50%;
    background: var(--surface);
    box-shadow: 0 1px 4px rgb(0 0 0 / 40%);
    cursor: pointer;
  }
  .marker:focus-visible {
    outline: 3px solid var(--accent);
  }
  .marker img {
    width: 100%;
    height: 100%;
    border-radius: 50%;
    object-fit: cover;
  }
  .count {
    position: absolute;
    right: -8px;
    top: -6px;
    min-width: 20px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--accent);
    color: #fff;
    font-size: 11px;
    font-weight: 600;
    line-height: 18px;
  }
  .controls {
    position: absolute;
    top: var(--space-2);
    right: var(--space-2);
    display: grid;
    gap: 2px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
  }
  .credit {
    position: absolute;
    right: 0;
    bottom: 0;
    margin: 0;
    padding: 1px 6px;
    background: rgb(255 255 255 / 80%);
    color: #333;
    font-size: 11px;
  }
  .credit a {
    color: inherit;
  }
  .footer {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    font-size: 12.5px;
    color: var(--muted);
  }
  .hint {
    flex: 1;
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
</style>
