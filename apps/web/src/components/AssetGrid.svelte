<script lang="ts">
  import { thumbnailUrl } from '../lib/api';
  import type { AssetSummary } from '../lib/api-types';
  import { formatCapture, formatDuration } from '../lib/format';
  import { blockAt, layout, listLayout, navigate, scrollToReveal, visible } from '../lib/grid';
  import { shortcutChange } from '../lib/organize';
  import { app } from '../lib/state.svelte';
  import { sectionLabel, sections } from '../lib/timeline';
  import Icon from './Icon.svelte';

  let { onAddFolder }: { onAddFolder: () => void } = $props();

  const GAP = 6;
  const PADDING = 12;
  /** Height of a section heading, including its space to the first row. */
  const HEADER = 40;
  /** Height of a row in the list view. */
  const ROW = 52;

  let viewport = $state<HTMLDivElement>();
  let width = $state(0);
  let height = $state(0);
  let scrollTop = $state(0);
  let failed = $state(new Set<string>());

  const count = $derived(app.total);
  const groupBy = $derived(app.groupBy);
  const parts = $derived(sections(app.timeline?.days ?? [], groupBy));
  const list = $derived(app.settings.viewMode === 'list');
  const grid = $derived(
    list
      ? listLayout(parts, ROW, groupBy === 'none' ? 0 : HEADER)
      : layout(width - PADDING * 2, app.settings.thumbSize, parts, GAP, groupBy === 'none' ? 0 : HEADER),
  );
  const win = $derived(visible(grid, scrollTop, height, 3));
  /** Section at the top edge while its own heading is scrolled away. */
  const current = $derived.by(() => {
    if (groupBy === 'none' || grid.blocks.length === 0) return null;
    const b = blockAt(grid, scrollTop);
    return grid.blocks[b]!.itemsTop <= scrollTop ? parts[b] : null;
  });

  $effect(() => {
    if (win.last >= 0) app.ensureRange(win.first, win.last);
  });

  // Switching between grid and list keeps the focused medium in view.
  let shownAsList: boolean | null = null;
  $effect(() => {
    const now = list;
    void grid;
    if (shownAsList !== null && shownAsList !== now && app.selected >= 0) reveal(app.selected);
    shownAsList = now;
  });

  function reveal(index: number) {
    if (!viewport) return;
    const top = scrollToReveal(grid, index, Math.max(0, viewport.scrollTop - PADDING), height - PADDING * 2);
    if (top !== null) viewport.scrollTop = top + (top > 0 ? PADDING : 0);
  }

  const modifier = (event: KeyboardEvent | MouseEvent) => event.ctrlKey || event.metaKey;

  function onKeydown(event: KeyboardEvent) {
    if (modifier(event) && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      void app.selectAll();
      return;
    }
    if (event.key === 'Escape' && app.selection.size > 1) {
      event.preventDefault();
      app.clearSelection();
      return;
    }
    if ((event.key === 'Delete' || event.key === 'Backspace') && !modifier(event) && !event.altKey) {
      if (app.selection.size > 0 || app.selected >= 0) {
        event.preventDefault();
        if (app.view.kind === 'trash') {
          if (app.can('purge')) app.askPurge();
        } else if (app.can('delete')) app.askTrash();
      }
      return;
    }
    if (!modifier(event) && !event.altKey) {
      const change = shortcutChange(event.key, app.targetsAllFavorite());
      if (change && (app.selection.size > 0 || app.selected >= 0)) {
        event.preventDefault();
        void app.change(change);
        return;
      }
    }
    if (event.key === 'Enter' && !modifier(event) && (app.selected >= 0 || app.selection.size === 2)) {
      event.preventDefault();
      void app.openViewer();
      return;
    }
    const next = navigate(event.key, Math.max(0, app.selected), grid, height);
    if (next === null) return;
    event.preventDefault();
    reveal(next);
    if (event.shiftKey) void app.selectRange(next);
    else app.selectOnly(next);
  }

  function onDoubleClick(event: MouseEvent) {
    const tile = (event.target as Element | null)?.closest<HTMLElement>('[data-index]');
    if (!tile) return;
    app.selectOnly(Number(tile.dataset.index));
    void app.openViewer(Number(tile.dataset.index));
  }

  // Touch (UX-08): a tap opens the medium; a long press starts selecting,
  // after which taps add and remove media until nothing is selected.
  const LONG_PRESS_MS = 500;
  let press: { index: number; x: number; y: number; timer: ReturnType<typeof setTimeout> } | null = null;
  let pressed = false;

  function onPointerDown(event: PointerEvent) {
    if (event.pointerType !== 'touch') return;
    const tile = (event.target as Element | null)?.closest<HTMLElement>('[data-index]');
    if (!tile) return;
    const index = Number(tile.dataset.index);
    pressed = false;
    press = {
      index,
      x: event.clientX,
      y: event.clientY,
      timer: setTimeout(() => {
        pressed = true;
        press = null;
        if (!app.touchSelecting) {
          app.touchSelecting = true;
          app.selectOnly(index);
        } else app.toggleSelected(index);
        navigator.vibrate?.(15);
      }, LONG_PRESS_MS),
    };
  }

  function endPress(event?: PointerEvent) {
    if (!press) return;
    if (event && event.type === 'pointermove' && Math.hypot(event.clientX - press.x, event.clientY - press.y) < 10) return;
    clearTimeout(press.timer);
    press = null;
  }

  $effect(() => {
    if (app.selection.size === 0) app.touchSelecting = false;
  });

  // One click handler on the listbox instead of one per tile.
  function onClick(event: MouseEvent) {
    const tile = (event.target as Element | null)?.closest<HTMLElement>('[data-index]');
    if (!tile) return;
    const index = Number(tile.dataset.index);
    if ((event as PointerEvent).pointerType === 'touch') {
      if (pressed) pressed = false;
      else if (app.touchSelecting) app.toggleSelected(index);
      else {
        app.selectOnly(index);
        void app.openViewer(index);
      }
      return;
    }
    if (event.shiftKey) void app.selectRange(index, modifier(event));
    else if (modifier(event)) app.toggleSelected(index);
    else app.selectOnly(index);
    viewport?.focus({ preventScroll: true });
  }

  /** Name, date and marks (the badges are hidden from screen readers). */
  function label(asset: AssetSummary): string {
    const parts = [
      app.t('grid.item', { name: asset.file_name, date: formatCapture(app.locale, asset.capture_local, 'short') }),
    ];
    if (asset.rating > 0) parts.push(app.tp('rating.stars', asset.rating));
    if (asset.favorite) parts.push(app.t('favorite.label'));
    if (asset.flag !== 'none') parts.push(app.t(`flag.${asset.flag}`));
    if (asset.motion) parts.push(app.t(`grid.motion.${asset.motion}`));
    return parts.join(', ');
  }

  // Drag and drop in an album's own order: the dragged media (the selection
  // when the tile is selected) go before the tile they are dropped on, or to
  // the end below the last row.
  const reorderable = $derived(app.view.kind === 'album' && app.order === 'manual');
  let dropTarget = $state<number | null>(null);
  let dragging = $state(false);

  function tileIndex(event: DragEvent): number | null {
    const tile = (event.target as Element | null)?.closest<HTMLElement>('[data-index]');
    return tile ? Number(tile.dataset.index) : null;
  }

  function onDragStart(event: DragEvent) {
    const index = tileIndex(event);
    const asset = index === null ? undefined : app.assetAt(index);
    if (!reorderable || index === null || !asset || !event.dataTransfer) {
      event.preventDefault();
      return;
    }
    if (!app.isSelected(asset.id)) app.selectOnly(index);
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('application/x-imgstow-album-order', asset.id);
    dragging = true;
  }

  function onDragOver(event: DragEvent) {
    if (!dragging) return;
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
    dropTarget = tileIndex(event) ?? count;
  }

  function onDrop(event: DragEvent) {
    if (!dragging) return;
    event.preventDefault();
    const target = tileIndex(event);
    dragging = false;
    dropTarget = null;
    void app.moveInAlbum(target);
  }

  function onDragEnd() {
    dragging = false;
    dropTarget = null;
  }

  /** Format with dimensions or duration, e.g. "JPEG · 4000 × 3000". */
  function describeMedia(asset: AssetSummary): string {
    const parts = [asset.format.toUpperCase()];
    if (asset.kind === 'video' && asset.duration_ms != null) parts.push(formatDuration(asset.duration_ms));
    else if (asset.width && asset.height) parts.push(`${asset.width} × ${asset.height}`);
    return parts.join(' · ');
  }

  function markFailed(id: string) {
    failed = new Set([...failed, id]);
  }
</script>

{#if count === 0 && !app.timeline}
  <div class="empty" aria-busy="true"></div>
{:else if count === 0 && app.view.kind === 'album' && !app.filtering}
  <div class="empty" role="status">
    <Icon name="album" size={36} />
    <p>{app.t('album.empty')}</p>
  </div>
{:else if count === 0 && app.view.kind === 'trash' && !app.filtering}
  <div class="empty" role="status">
    <Icon name="trash" size={36} />
    <p>{app.t('trash.isEmpty')}</p>
  </div>
{:else if count === 0 && app.view.kind === 'smart' && !app.filtering}
  <div class="empty" role="status">
    <Icon name="smart" size={36} />
    <p>{app.t('smart.empty')}</p>
  </div>
{:else if count === 0 && (app.minRating > 0 || app.mark !== 'all' || app.search)}
  <div class="empty" role="status">
    <Icon name="image" size={36} />
    <p>{app.t('grid.emptyFiltered')}</p>
    <button class="button" type="button" onclick={() => void app.clearFilters()}>{app.t('grid.clearFilters')}</button>
  </div>
{:else if count === 0 && app.kind}
  <div class="empty" role="status">
    <Icon name={app.kind === 'videos' ? 'video' : 'image'} size={36} />
    <p>{app.t(app.kind === 'videos' ? 'grid.emptyVideos' : 'grid.emptyPhotos')}</p>
    <button class="button" type="button" onclick={() => void app.setKind(null)}>{app.t('view.kindAll')}</button>
  </div>
{:else if count === 0}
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
    ondblclick={onDoubleClick}
    onkeydown={onKeydown}
    onclick={onClick}
    onpointerdown={onPointerDown}
    onpointermove={endPress}
    onpointerup={() => endPress()}
    onpointercancel={() => endPress()}
    oncontextmenu={(e) => {
      if (app.touchSelecting || press) e.preventDefault();
    }}
    ondragstart={onDragStart}
    ondragover={onDragOver}
    ondrop={onDrop}
    ondragend={onDragEnd}
    role="listbox"
    aria-multiselectable="true"
    tabindex="0"
    aria-label={app.t(app.order === 'manual' ? 'grid.labelManual' : app.order === 'oldest' ? 'grid.labelOldest' : 'grid.label')}
    aria-activedescendant={app.selected >= 0 ? `asset-${app.selected}` : undefined}
  >
    {#if current}
      <div class="current" aria-hidden="true">
        <span>{sectionLabel(app.locale, current.key, groupBy)}</span>
      </div>
    {/if}
    <div class="canvas" style:height="{grid.totalHeight}px">
      {#each win.headers as b (grid.blocks[b]!.start)}
        {@const block = grid.blocks[b]!}
        {@const part = parts[b]!}
        <div class="section" role="presentation" style:top="{block.top}px">
          <h2>{sectionLabel(app.locale, part.key, groupBy)}</h2>
          <span>{app.tp('status.count', part.count)}</span>
        </div>
      {/each}
      {#each win.items as item (item.index)}
        {@const index = item.index}
        {@const asset = app.assetAt(index)}
        <div
          id="asset-{index}"
          data-index={index}
          tabindex="-1"
          class="tile"
          class:row={list}
          class:focused={index === app.selected}
          class:selected={asset ? app.isSelected(asset.id) : false}
          class:unavailable={asset && !asset.available}
          class:drop-before={dropTarget === index}
          draggable={reorderable && !!asset}
          role="option"
          aria-selected={asset ? app.isSelected(asset.id) : false}
          aria-setsize={count}
          aria-posinset={index + 1}
          aria-label={asset ? label(asset) : app.t('common.loading')}
          style:top="{item.top}px"
          style:left="{item.left}px"
          style:width={list ? '100%' : `${grid.cell - GAP}px`}
          style:height="{grid.cell - (list ? 2 : GAP)}px"
        >
          {#if asset && list}
            <span class="thumb">
              {#if failed.has(asset.id) || !asset.available}
                <Icon name={asset.kind === 'video' ? 'video' : 'image'} size={18} />
              {:else}
                <img
                  src={thumbnailUrl(asset.id, asset.edit)}
                  alt=""
                  loading="lazy"
                  decoding="async"
                  draggable="false"
                  onerror={() => markFailed(asset.id)}
                />
              {/if}
            </span>
            <span class="name" title={asset.file_name}>{asset.file_name}</span>
            <span class="cell">{formatCapture(app.locale, asset.capture_local, 'medium')}</span>
            <span class="cell muted">{describeMedia(asset)}</span>
            <span class="cell row-marks" aria-hidden="true">
              {#if asset.flag === 'pick'}<span class="pick">✓</span>{/if}
              {#if asset.flag === 'reject'}<span class="reject">✕</span>{/if}
              {#if asset.favorite}<span class="fav">♥</span>{/if}
              {#if asset.rating > 0}<span>{'★'.repeat(asset.rating)}</span>{/if}
            </span>
            <span class="cell state">
              {#if !asset.available}
                <Icon name="offline" size={14} /><span>{app.t('grid.unavailable')}</span>
              {/if}
            </span>
          {:else if asset}
            {#if failed.has(asset.id) || !asset.available}
              <div class="placeholder">
                <Icon name={asset.kind === 'video' ? 'video' : 'image'} size={28} />
                <span>{asset.format.toUpperCase()}</span>
                <span class="small">{asset.available ? app.t('grid.noPreview') : app.t('grid.unavailable')}</span>
              </div>
            {:else}
              <img
                src={thumbnailUrl(asset.id, asset.edit)}
                alt=""
                loading="lazy"
                decoding="async"
                draggable="false"
                onerror={() => markFailed(asset.id)}
              />
            {/if}
            {#if asset.kind === 'video'}
              <span class="badge"><Icon name="video" size={13} />{asset.duration_ms != null ? formatDuration(asset.duration_ms) : ''}</span>
            {/if}
            {#if asset.motion}
              <span class="badge motion" aria-hidden="true"><Icon name="play" size={11} />{app.t('grid.motion')}</span>
            {/if}
            {#if asset.rating > 0 || asset.favorite || asset.flag !== 'none'}
              <span class="marks" aria-hidden="true">
                {#if asset.flag === 'pick'}<span class="pick">✓</span>{/if}
                {#if asset.flag === 'reject'}<span class="reject">✕</span>{/if}
                {#if asset.favorite}<span class="fav">♥</span>{/if}
                {#if asset.rating > 0}<span>★{asset.rating}</span>{/if}
              </span>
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
{#if app.touchSelecting}
  <div class="select-bar" role="toolbar" aria-label={app.t('select.bar')}>
    <strong>{app.tp('select.count', app.selection.size)}</strong>
    <button class="button small" type="button" onclick={() => (app.detailsOverlay = true)}>{app.t('select.organize')}</button>
    <button class="button small primary" type="button" onclick={() => app.endTouchSelection()}>{app.t('select.done')}</button>
  </div>
{/if}

<style>
  .select-bar {
    position: fixed;
    left: 50%;
    bottom: 48px;
    transform: translateX(-50%);
    z-index: 30;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface);
    box-shadow: 0 4px 16px rgb(0 0 0 / 0.2);
  }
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
  /* Sticky, zero-height holder: the label floats over the first row. */
  .current {
    position: sticky;
    top: -12px;
    height: 0;
    z-index: 2;
  }
  .current span {
    display: inline-block;
    margin-top: 6px;
    padding: 3px 10px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--surface) 92%, transparent);
    box-shadow: var(--shadow);
    font-size: 12.5px;
    font-weight: 600;
  }
  .section {
    position: absolute;
    left: 0;
    right: 0;
    height: 34px;
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    padding-top: 6px;
  }
  .section h2 {
    font-size: 14px;
    font-weight: 600;
  }
  .section span {
    color: var(--muted);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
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
  /* Focus inside a multi-selection: a dashed outline on top of the ring. */
  .tile.focused:not(.selected)::after {
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .tile.focused.selected::after {
    box-shadow:
      inset 0 0 0 3px var(--accent),
      inset 0 0 0 5px var(--surface),
      inset 0 0 0 7px var(--accent);
  }
  .marks {
    position: absolute;
    left: 6px;
    top: 6px;
    display: inline-flex;
    gap: 4px;
    padding: 1px 6px;
    border-radius: 999px;
    background: rgb(0 0 0 / 0.6);
    color: #fff;
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .marks .fav {
    color: #ff8fa3;
  }
  .marks .pick {
    color: #8fe3a0;
  }
  .marks .reject {
    color: #ffb08f;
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
  .badge.motion {
    right: auto;
    left: 6px;
    top: 6px;
    bottom: auto;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    font-size: 10.5px;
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
  .tile.drop-before::before {
    content: '';
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 4px;
    border-radius: 2px;
    background: var(--accent);
    z-index: 2;
  }
  /* List view: one medium per row. */
  .tile.row {
    display: grid;
    grid-template-columns: 40px minmax(0, 2fr) minmax(0, 1.3fr) minmax(0, 1.2fr) 6.5em minmax(0, 0.9fr);
    align-items: center;
    gap: var(--space-3);
    padding: 0 var(--space-2);
    background: transparent;
    border-bottom: 1px solid var(--border);
    border-radius: 0;
    font-size: 13px;
  }
  .tile.row.selected {
    background: var(--accent-soft);
  }
  .tile.row.selected::after,
  .tile.row.focused.selected::after {
    box-shadow: inset 3px 0 0 var(--accent);
  }
  .tile.row.drop-before::before {
    top: 0;
    left: 0;
    right: 0;
    bottom: auto;
    width: auto;
    height: 3px;
  }
  .row .thumb {
    width: 40px;
    height: 40px;
    display: grid;
    place-content: center;
    overflow: hidden;
    border-radius: var(--radius-small);
    background: var(--tile);
    color: var(--muted);
  }
  .row .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .tile.row.unavailable .thumb img {
    opacity: 0.45;
  }
  .row .name,
  .row .cell {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .row .name {
    font-weight: 500;
  }
  .row .cell {
    font-variant-numeric: tabular-nums;
  }
  .row .muted {
    color: var(--muted);
  }
  .row-marks {
    display: inline-flex;
    gap: 4px;
    color: var(--muted);
  }
  .row-marks .fav {
    color: #d6336c;
  }
  .row-marks .pick {
    color: #2b8a3e;
  }
  .row-marks .reject {
    color: #c2410c;
  }
  .row .state {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
  }
</style>
