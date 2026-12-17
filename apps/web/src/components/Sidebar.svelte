<script lang="ts">
  import { formatTimestamp } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let { onAddFolder }: { onAddFolder: () => void } = $props();

  const busyFolders = $derived(new Set(app.activeJobs.map((j) => j.storage_root_id)));
  const missingTools = $derived((app.system?.tools ?? []).filter((t) => !t.available));
</script>

<nav class="sidebar" aria-label={app.t('sidebar.label')}>
  <section>
    <h2>{app.t('sidebar.library')}</h2>
    <ul>
      <li><span class="item current" aria-current="page"><Icon name="image" size={16} /> {app.t('sidebar.allMedia')}</span></li>
    </ul>
  </section>
  <section>
    <h2>{app.t('sidebar.folders')}</h2>
    <ul>
      {#each app.folders as folder (folder.id)}
        <li class="folder">
          <div class="item" title={folder.location}>
            <Icon name={folder.availability === 'offline' ? 'offline' : 'folder'} size={16} />
            <div class="text">
              <span class="name">{folder.display_name}</span>
              <span class="meta">
                {#if folder.availability === 'offline'}<strong class="offline">{app.t('sidebar.offline')}</strong> · {/if}
                <span>{app.t('sidebar.readOnly')}</span> ·
                {folder.last_scan_at
                  ? app.t('sidebar.lastScan', { time: formatTimestamp(app.locale, folder.last_scan_at) })
                  : app.t('sidebar.neverScanned')}
              </span>
            </div>
          </div>
          <button
            class="icon-button"
            type="button"
            disabled={busyFolders.has(folder.id)}
            aria-label={app.t('sidebar.rescan', { folder: folder.display_name })}
            title={app.t('sidebar.rescan', { folder: folder.display_name })}
            onclick={() => void app.scan(folder.id)}
          >
            <Icon name="refresh" size={16} />
          </button>
        </li>
      {/each}
    </ul>
    <button class="button quiet add" type="button" onclick={onAddFolder}>
      <Icon name="plus" size={16} />
      {app.t('sidebar.addFolder')}
    </button>
  </section>
  {#if missingTools.length > 0}
    <section class="tools" role="status">
      <h2>{app.t('sidebar.tools')}</h2>
      {#each missingTools as tool (tool.name)}
        <p><Icon name="warning" size={14} /> {app.t('sidebar.toolMissing', { tool: tool.name })}</p>
      {/each}
    </section>
  {/if}
</nav>

<style>
  .sidebar {
    width: var(--sidebar-width);
    flex: none;
    overflow-y: auto;
    padding: var(--space-4) var(--space-2);
    border-right: 1px solid var(--border);
    background: var(--surface);
    display: grid;
    align-content: start;
    gap: var(--space-5);
  }
  h2 {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--muted);
    padding: 0 var(--space-2);
    margin-bottom: var(--space-2);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 2px;
  }
  .item {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    padding: 6px var(--space-2);
    border-radius: var(--radius-small);
    min-width: 0;
    flex: 1;
  }
  .item :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--muted);
  }
  .current {
    background: var(--accent-soft);
    font-weight: 600;
  }
  .current :global(svg) {
    color: var(--accent);
  }
  .folder {
    display: flex;
    align-items: flex-start;
  }
  .text {
    display: grid;
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
  }
  .offline {
    color: var(--danger);
    font-weight: 600;
  }
  .add {
    margin-top: var(--space-2);
    color: var(--muted);
  }
  .tools p {
    margin: 0;
    padding: 0 var(--space-2);
    display: flex;
    gap: var(--space-2);
    align-items: center;
    color: var(--warning);
    font-size: 12.5px;
  }
</style>
