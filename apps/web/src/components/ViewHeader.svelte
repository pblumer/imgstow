<script lang="ts">
  // Title of the current view: "All media" or the folder breadcrumb, plus the
  // subfolder switch for folder views.
  import { app } from '../lib/state.svelte';
  import type { KindFilter, StorageFilter, TimelineOrder } from '../lib/api-types';
  import { MARK_FILTERS, type MarkFilter } from '../lib/organize';
  import { GROUP_BY, type GroupBy } from '../lib/timeline';
  import { crumbs } from '../lib/tree';
  import { albumPath } from '../lib/albums';
  import type { Album, SmartAlbum } from '../lib/api-types';
  import { describeRule } from '../lib/smart';
  import { formatCapture } from '../lib/format';
  import Icon from './Icon.svelte';

  // On phones the filters fold away behind a button (UX-08).
  let filtersOpen = $state(false);
  const activeFilters = $derived(
    (app.kind ? 1 : 0) + (app.storage ? 1 : 0) + (app.minRating > 0 ? 1 : 0) + (app.mark !== 'all' ? 1 : 0),
  )

  let {
    onEditAlbum,
    onEditSmartAlbum,
  }: { onEditAlbum: (album: Album) => void; onEditSmartAlbum: (smart: SmartAlbum) => void } = $props();
  /** Retention choices; a value set elsewhere (e.g. through the API) is kept. */
  const retentionChoices = $derived(
    [...new Set([7, 14, 30, 60, 90, 365, app.library?.trash_retention_days ?? 30])].sort((a, b) => a - b),
  );
  const smart = $derived(app.view.kind === 'smart' ? app.smartAlbum(app.view.smart) : undefined);
  const ruleText = $derived(
    smart
      ? describeRule(
          app,
          smart.rule,
          (day) => formatCapture(app.locale, `${day}T00:00:00`, 'short'),
          (id) => app.folderName(id),
        ).join(' · ')
      : '',
  );
  const album = $derived(app.view.kind === 'album' ? app.album(app.view.album) : undefined);
  const STORAGE_FILTERS: StorageFilter[] = ['local', 'remote', 'offline_copy', 'unreachable'];
  const albumOffline = $derived(!!album && !!app.offline?.pinned_albums.includes(album.id));
  $effect(() => {
    if (album && app.offline === null) void app.loadOffline();
  });
  const albumFolders = $derived(album ? albumPath(app.albums, album.id).slice(0, -1) : []);

  const folderId = $derived(app.view.kind === 'folder' ? app.view.folder : null);
  const folder = $derived(app.folders.find((f) => f.id === folderId));
  const path = $derived(app.view.kind === 'folder' ? app.view.path : '');
  const segments = $derived(crumbs(path));
  const hasSubfolders = $derived((app.currentNode?.total_count ?? 0) > (app.currentNode?.media_count ?? 0));
</script>

<div class="header">
  {#if album}
    <h1 class="album-title">
      {#each albumFolders as f (f.id)}<span class="muted">{f.name} ›</span>{/each}
      {album.name}
    </h1>
    <button
      class="icon-button"
      type="button"
      title={app.t('album.edit', { name: album.name })}
      aria-label={app.t('album.edit', { name: album.name })}
      onclick={() => onEditAlbum(album)}
    >
      <Icon name="more" size={16} />
    </button>
    {#if album.kind === 'album'}
      <button
        class="button quiet small"
        type="button"
        aria-pressed={albumOffline}
        title={app.t('offline.albumHint')}
        onclick={() => void app.pinOffline(!albumOffline, [album.id])}
      >
        <Icon name="cloud" size={14} />{app.t('offline.album')}
      </button>
    {/if}
  {:else if smart}
    <h1>{smart.name}</h1>
    <button
      class="icon-button"
      type="button"
      title={app.t('album.edit', { name: smart.name })}
      aria-label={app.t('album.edit', { name: smart.name })}
      onclick={() => onEditSmartAlbum(smart)}
    >
      <Icon name="more" size={16} />
    </button>
    <span class="rule" title={ruleText}>{ruleText}</span>
  {:else if app.view.kind === 'trash'}
    <h1>{app.t('trash.title')}</h1>
  {:else if app.view.kind === 'map'}
    <h1>{app.t('sidebar.map')}</h1>
  {:else if app.view.kind === 'place'}
    <h1>{app.t('map.place')}</h1>
    <button class="button" type="button" onclick={() => app.showMap()}>{app.t('map.back')}</button>
  {:else if app.view.kind === 'tag'}
    <h1><span class="muted">{app.t('sidebar.tags')}:</span> {app.view.tag}</h1>
  {:else if app.view.kind === 'all' || !folder}
    <h1>{app.t('sidebar.allMedia')}</h1>
  {:else}
    <nav aria-label={app.t('view.path')}>
      <ol>
        <li>
          {#if segments.length === 0}
            <h1 aria-current="page">{folder.display_name}</h1>
          {:else}
            <button type="button" onclick={() => void app.showFolder(folder.id, '')}>{folder.display_name}</button>
          {/if}
        </li>
        {#each segments as segment, i (segment.path)}
          <li>
            <span class="sep" aria-hidden="true">›</span>
            {#if i === segments.length - 1}
              <h1 aria-current="page">{segment.name}</h1>
            {:else}
              <button type="button" onclick={() => void app.showFolder(folder.id, segment.path)}>{segment.name}</button>
            {/if}
          </li>
        {/each}
      </ol>
    </nav>
  {/if}
  <span class="count">{app.tp('status.count', app.total)}</span>
  <div class="spacer"></div>
  {#if app.view.kind === 'folder' && (hasSubfolders || app.settings.includeSubfolders)}
    <label class="switch">
      <input
        type="checkbox"
        checked={app.settings.includeSubfolders}
        onchange={(e) => void app.setIncludeSubfolders(e.currentTarget.checked)}
      />
      {app.t('view.includeSubfolders')}
    </label>
  {/if}
  <div class="controls">
    <input
      class="input search"
      type="search"
      maxlength="200"
      value={app.searchInput}
      placeholder={app.t('view.searchPlaceholder')}
      aria-label={app.t('view.search')}
      title={app.t('view.searchHint')}
      oninput={(e) => app.setSearchInput(e.currentTarget.value)}
      onkeydown={(e) => {
        if (e.key === 'Enter') void app.applySearch();
        else if (e.key === 'Escape' && app.searchInput) {
          e.stopPropagation();
          app.setSearchInput('');
          void app.applySearch();
        }
      }}
    />
    <button
      class="button small filters-toggle"
      class:active={activeFilters > 0}
      type="button"
      aria-expanded={filtersOpen}
      aria-controls="view-filters"
      onclick={() => (filtersOpen = !filtersOpen)}
    >
      {activeFilters > 0 ? app.t('view.filtersActive', { count: activeFilters }) : app.t('view.filters')}
    </button>
    <div class="filters" class:open={filtersOpen} id="view-filters">
      <label>
        <span class="visually-hidden">{app.t('view.kind')}</span>
        <select
          value={app.kind ?? 'all'}
          onchange={(e) => {
            const v = e.currentTarget.value;
            void app.setKind(v === 'all' ? null : (v as KindFilter));
          }}
        >
          <option value="all">{app.t('view.kindAll')}</option>
          <option value="photos">{app.t('view.kindPhotos')}</option>
          <option value="videos">{app.t('view.kindVideos')}</option>
        </select>
      </label>
      <label>
        <span class="visually-hidden">{app.t('view.storage')}</span>
        <select
          aria-label={app.t('view.storage')}
          value={app.storage ?? 'all'}
          onchange={(e) => {
            const v = e.currentTarget.value;
            void app.setStorage(v === 'all' ? null : (v as StorageFilter));
          }}
        >
          <option value="all">{app.t('view.storageAll')}</option>
          {#each STORAGE_FILTERS as s (s)}
            <option value={s}>{app.t(`view.storage.${s}`)}</option>
          {/each}
        </select>
      </label>
      <label>
        <span class="visually-hidden">{app.t('view.rating')}</span>
        <select value={String(app.minRating)} onchange={(e) => void app.setMinRating(Number(e.currentTarget.value))}>
          <option value="0">{app.t('view.ratingAll')}</option>
          {#each [1, 2, 3, 4, 5] as n (n)}
            <option value={String(n)}>{app.tp('view.ratingMin', n)}</option>
          {/each}
        </select>
      </label>
      <label>
        <span class="visually-hidden">{app.t('view.mark')}</span>
        <select value={app.mark} onchange={(e) => void app.setMark(e.currentTarget.value as MarkFilter)}>
          {#each MARK_FILTERS as m (m)}
            <option value={m}>{app.t(`mark.${m}`)}</option>
          {/each}
        </select>
      </label>
      <label>
        <span class="visually-hidden">{app.t('view.order')}</span>
        <select value={app.order} onchange={(e) => void app.setOrder(e.currentTarget.value as TimelineOrder)}>
          {#if album}
            <option value="manual">{app.t('view.orderManual')}</option>
          {/if}
          <option value="newest">{app.t('view.orderNewest')}</option>
          <option value="oldest">{app.t('view.orderOldest')}</option>
        </select>
      </label>
      <div class="segmented view-mode" role="group" aria-label={app.t('view.mode')}>
        {#each ['grid', 'list'] as const as mode (mode)}
          <button
            type="button"
            class="icon-button"
            aria-pressed={app.settings.viewMode === mode}
            title={app.t(`view.mode.${mode}`)}
            aria-label={app.t(`view.mode.${mode}`)}
            onclick={() => app.updateSettings({ viewMode: mode })}
          >
            <Icon name={mode} size={16} />
          </button>
        {/each}
      </div>
      <label>
        <span class="visually-hidden">{app.t('view.groupBy')}</span>
        <select
          value={app.groupBy}
          disabled={app.order === 'manual'}
          title={app.order === 'manual' ? app.t('view.groupManual') : undefined}
          onchange={(e) => app.setGroupBy(e.currentTarget.value as GroupBy)}
        >
          {#each GROUP_BY as g (g)}
            <option value={g}>{app.t(`view.group.${g}`)}</option>
          {/each}
        </select>
      </label>
    </div>
  </div>
</div>
{#if app.view.kind === 'trash'}
  <div class="trash-bar">
    <p>{app.t('trash.info', { days: app.library?.trash_retention_days ?? 30 })}</p>
    <label>
      <span>{app.t('trash.retention')}</span>
      <select
        value={app.library?.trash_retention_days ?? 30}
        onchange={(e) => void app.setTrashRetention(Number(e.currentTarget.value))}
      >
        {#each retentionChoices as days (days)}
          <option value={days}>{app.tp('trash.days', days)}</option>
        {/each}
      </select>
    </label>
    <button class="button small" type="button" disabled={app.trashCount === 0} onclick={() => app.askEmptyTrash()}>
      {app.t('trash.empty')}
    </button>
  </div>
{/if}

<style>
  .controls {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
  }
  .filters {
    display: contents;
  }
  .filters-toggle {
    display: none;
  }
  @media (max-width: 640px) {
    .header {
      flex-wrap: wrap;
      gap: var(--space-2);
      padding: var(--space-2) var(--space-3);
    }
    .controls {
      width: 100%;
      justify-content: flex-start;
    }
    .search {
      flex: 1;
      width: auto;
      min-width: 0;
    }
    .filters-toggle {
      display: inline-flex;
    }
    .filters-toggle.active {
      border-color: var(--accent);
      color: var(--accent-strong);
    }
    .filters {
      display: none;
    }
    .filters.open {
      display: flex;
      flex-wrap: wrap;
      gap: var(--space-2);
      width: 100%;
    }
  }
  .search {
    width: 20ch;
    min-height: 30px;
    padding: 4px 8px;
  }
  .rule {
    flex-shrink: 0;
    max-width: 32ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted);
    font-size: 12.5px;
  }
  .album-title {
    display: inline-flex;
    gap: var(--space-1);
  }
  .muted {
    color: var(--muted);
    font-weight: 500;
  }
  select {
    min-height: 28px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
  .header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: 44px;
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  h1 {
    font-size: 15px;
    display: inline;
    white-space: nowrap;
  }
  ol {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px;
  }
  li {
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }
  ol button {
    border: 0;
    background: transparent;
    padding: 2px 4px;
    border-radius: var(--radius-small);
    color: var(--muted);
    cursor: pointer;
    font-size: 15px;
  }
  ol button:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .sep {
    color: var(--muted);
    padding: 0 2px;
  }
  .count {
    color: var(--muted);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }
  .switch {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
    font-size: 13px;
    cursor: pointer;
    white-space: nowrap;
  }
  .trash-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    font-size: 12.5px;
  }
  .trash-bar p {
    flex: 1;
    min-width: 24ch;
    margin: 0;
    color: var(--muted);
  }
  .trash-bar label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .switch input {
    accent-color: var(--accent);
  }
  .view-mode {
    display: inline-flex;
    gap: 2px;
  }
  .view-mode [aria-pressed='true'] {
    background: var(--accent-soft);
    color: var(--accent-strong);
  }
</style>
