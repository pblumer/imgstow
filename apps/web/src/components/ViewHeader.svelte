<script lang="ts">
  // Title of the current view: "All media" or the folder breadcrumb, plus the
  // subfolder switch for folder views.
  import { app } from '../lib/state.svelte';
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
</div>

<style>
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
