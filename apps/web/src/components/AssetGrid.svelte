<script lang="ts">
  import { thumbnailUrl } from '../lib/api';
  import { formatCapture, formatDuration } from '../lib/format';
  import { layout, navigate, scrollToReveal, visibleWindow } from '../lib/grid';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let { onAddFolder }: { onAddFolder: () => void } = $props();

  const GAP = 6;
  const PADDING = 12;

  let viewport = $state<HTMLDivElement>();
  let width = $state(0);
  let height = $state(0);
  let scrollTop = $state(0);
  let failed = $state(new Set<string>());

  const count = $derived(app.total);
  const grid = $derived(layout(width - PADDING * 2, app.settings.thumbSize, count, GAP));
  const win = $derived(visibleWindow(grid, scrollTop, height, count, 3));
  const indices = $derived(Array.from({ length: Math.max(0, win.end - win.start) }, (_, k) => win.start + k));

  $effect(() => {
    if (win.end > 0) void app.ensureLoaded(win.end - 1);
  });

  function reveal(index: number) {
    if (!viewport) return;
    const top = scrollToReveal(grid, index, Math.max(0, viewport.scrollTop - PADDING), height - PADDING * 2);
    if (top !== null) viewport.scrollTop = top + (top > 0 ? PADDING : 0);
  }

  function onKeydown(event: KeyboardEvent) {
    const pageRows = Math.max(1, Math.floor(height / grid.cell));
    const next = navigate(event.key, Math.max(0, app.selected), Math.min(count, app.assets.length), grid.columns, pageRows);
    if (next === null) return;
    event.preventDefault();
    void app.select(next);
    reveal(next);
  }

  // One click handler on the listbox instead of one per tile.
  function onClick(event: MouseEvent) {
    const tile = (event.target as Element | null)?.closest<HTMLElement>('[data-index]');
    if (!tile) return;
    void app.select(Number(tile.dataset.index));
    viewport?.focus({ preventScroll: true });
  }

  function markFailed(id: string) {
    failed = new Set([...failed, id]);
  }
</script>

{#if count === 0}
  <div class="empty" role="status">
    <Icon name="image" size={36} />
    {#if app.view.kind === 'all'}<h2>{app.t('grid.emptyTitle')}</h2>{/if}
    {#if app.folders.length === 0}
      <p>{app.t('grid.emptyNoFolder')}</p>
      <button class="button primary" type="button" onclick={onAddFolder}>{app.t('sidebar.addFolder')}</button>
    {:else if app.view.kind === 'folder' && (app.currentNode?.total_count ?? 0) > 0 && !app.settings.includeSubfolders}
      <p>{app.t('grid.emptyFolder')}</p>
      <button class="button" type="button" onclick={() => void app.setIncludeSubfolders(true)}>
        {app.t('grid.showSubfolders')}
      </button>
    {:else if app.activeJobs.length > 0}
      <p>{app.t('grid.emptyScanning')}</p>
    {:else if app.view.kind === 'folder'}
      <p>{app.t('grid.emptyFolderNothing')}</p>
    {:else}
      <p>{app.t('grid.emptyNothing')}</p>
    {/if}
  </div>
{:else}
  <div
    class="viewport"
    bind:this={viewport}
    bind:clientWidth={width}
    bind:clientHeight={height}
    onscroll={() => (scrollTop = Math.max(0, (viewport?.scrollTop ?? 0) - PADDING))}
    onkeydown={onKeydown}
    onclick={onClick}
    role="listbox"
    tabindex="0"
    aria-label={app.t('grid.label')}
    aria-activedescendant={app.selected >= 0 ? `asset-${app.selected}` : undefined}
  >
    <div class="canvas" style:height="{grid.totalHeight}px">
      {#each indices as index (index)}
        {@const asset = app.assets[index]}
        {@const row = Math.floor(index / grid.columns)}
        {@const col = index % grid.columns}
        <div
          id="asset-{index}"
          data-index={index}
          tabindex="-1"
          class="tile"
          class:selected={index === app.selected}
          class:unavailable={asset && !asset.available}
          role="option"
          aria-selected={index === app.selected}
          aria-setsize={count}
          aria-posinset={index + 1}
          aria-label={asset
            ? app.t('grid.item', { name: asset.file_name, date: formatCapture(app.locale, asset.capture_local, 'short') })
            : app.t('common.loading')}
          style:top="{row * grid.cell}px"
          style:left="{col * grid.cell}px"
          style:width="{grid.cell - GAP}px"
          style:height="{grid.cell - GAP}px"
        >
          {#if asset}
            {#if failed.has(asset.id) || !asset.available}
              <div class="placeholder">
                <Icon name={asset.kind === 'video' ? 'video' : 'image'} size={28} />
                <span>{asset.format.toUpperCase()}</span>
                <span class="small">{asset.available ? app.t('grid.noPreview') : app.t('grid.unavailable')}</span>
              </div>
            {:else}
              <img src={thumbnailUrl(asset.id)} alt="" loading="lazy" decoding="async" onerror={() => markFailed(asset.id)} />
            {/if}
            {#if asset.kind === 'video'}
              <span class="badge"><Icon name="video" size={13} />{asset.duration_ms != null ? formatDuration(asset.duration_ms) : ''}</span>
            {/if}
            {#if !asset.available}
              <span class="badge left"><Icon name="offline" size={13} /><span class="visually-hidden">{app.t('grid.unavailable')}</span></span>
            {/if}
          {/if}
        </div>
      {/each}
    </div>
  </div>
{/if}

<style>
  .viewport {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 12px;
    outline-offset: -2px;
  }
  .canvas {
    position: relative;
  }
  .tile {
    position: absolute;
    overflow: hidden;
    border-radius: var(--radius-small);
    background: var(--tile);
    cursor: pointer;
  }
  .tile img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  /* Drawn above the image; a second inner ring keeps it visible on any photo. */
  .tile::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: inherit;
    pointer-events: none;
  }
  .tile.selected::after {
    box-shadow:
      inset 0 0 0 3px var(--accent),
      inset 0 0 0 5px var(--surface);
  }
  .tile.unavailable img {
    opacity: 0.45;
  }
  .placeholder {
    height: 100%;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 2px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    text-align: center;
    padding: var(--space-2);
  }
  .placeholder .small {
    font-weight: 400;
  }
  .badge {
    position: absolute;
    right: 6px;
    bottom: 6px;
    display: inline-flex;
    gap: 3px;
    align-items: center;
    padding: 1px 6px;
    border-radius: 999px;
    background: rgb(0 0 0 / 0.6);
    color: #fff;
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .badge.left {
    right: auto;
    left: 6px;
  }
  .empty {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: var(--space-3);
    color: var(--muted);
    text-align: center;
    padding: var(--space-6);
  }
  .empty h2 {
    color: var(--text);
    font-size: 16px;
  }
  .empty p {
    margin: 0;
    max-width: 40ch;
  }
</style>
