<script lang="ts">
  // Title of the current view: "All media" or the folder breadcrumb, plus the
  // subfolder switch for folder views.
  import { app } from '../lib/state.svelte';
  import type { KindFilter, TimelineOrder } from '../lib/api-types';
  import { GROUP_BY, type GroupBy } from '../lib/timeline';
  import { crumbs } from '../lib/tree';

  const folderId = $derived(app.view.kind === 'folder' ? app.view.folder : null);
  const folder = $derived(app.folders.find((f) => f.id === folderId));
  const path = $derived(app.view.kind === 'folder' ? app.view.path : '');
  const segments = $derived(crumbs(path));
  const hasSubfolders = $derived((app.currentNode?.total_count ?? 0) > (app.currentNode?.media_count ?? 0));
</script>

<div class="header">
  {#if app.view.kind === 'all' || !folder}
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
      <span class="visually-hidden">{app.t('view.order')}</span>
      <select value={app.settings.order} onchange={(e) => void app.setOrder(e.currentTarget.value as TimelineOrder)}>
        <option value="newest">{app.t('view.orderNewest')}</option>
        <option value="oldest">{app.t('view.orderOldest')}</option>
      </select>
    </label>
    <label>
      <span class="visually-hidden">{app.t('view.groupBy')}</span>
      <select value={app.settings.groupBy} onchange={(e) => app.setGroupBy(e.currentTarget.value as GroupBy)}>
        {#each GROUP_BY as g (g)}
          <option value={g}>{app.t(`view.group.${g}`)}</option>
        {/each}
      </select>
    </label>
  </div>
</div>

<style>
  .controls {
    display: flex;
    gap: var(--space-2);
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
  .switch input {
    accent-color: var(--accent);
  }
</style>
