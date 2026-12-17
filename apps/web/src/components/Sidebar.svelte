<script lang="ts">
  import { app } from '../lib/state.svelte';
  import FolderTree from './FolderTree.svelte';
  import Icon from './Icon.svelte';

  let { onAddFolder }: { onAddFolder: () => void } = $props();

  const busyFolders = $derived(new Set(app.activeJobs.map((j) => j.storage_root_id)));
  const missingTools = $derived((app.system?.tools ?? []).filter((t) => !t.available));
</script>

<nav class="sidebar" aria-label={app.t('sidebar.label')}>
  <section>
    <h2>{app.t('sidebar.library')}</h2>
    <button
      class="item"
      class:current={app.view.kind === 'all'}
      type="button"
      aria-current={app.view.kind === 'all' ? 'page' : undefined}
      onclick={() => void app.showAll()}
    >
      <Icon name="image" size={16} />
      {app.t('sidebar.allMedia')}
    </button>
  </section>
  <section>
    <h2>{app.t('sidebar.folders')}</h2>
    {#each app.folders as folder (folder.id)}
      <FolderTree {folder} busy={busyFolders.has(folder.id)} />
    {/each}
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
  .item {
    width: 100%;
    display: flex;
    gap: var(--space-2);
    align-items: center;
    min-height: 32px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-small);
    background: transparent;
    text-align: left;
    cursor: pointer;
  }
  .item:hover {
    background: var(--surface-2);
  }
  .item :global(svg) {
    color: var(--muted);
  }
  .current {
    background: var(--accent-soft);
    font-weight: 600;
  }
  .current :global(svg) {
    color: var(--accent);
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
