<script lang="ts">
  // The real folder structure below one referenced folder, as a disclosure list.
  import type { FolderNode, StorageRoot } from '../lib/api-types';
  import { formatTimestamp } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import { childrenByParent } from '../lib/tree';
  import Icon from './Icon.svelte';

  let { folder, busy, onRules }: { folder: StorageRoot; busy: boolean; onRules: (folder: StorageRoot) => void } = $props();
  const hasRules = $derived(
    (folder.scan_filter?.include?.length ?? 0) + (folder.scan_filter?.exclude?.length ?? 0) > 0 ||
      !!folder.auto_scan_minutes,
  );

  const nodes = $derived(app.trees[folder.id] ?? []);
  const children = $derived(childrenByParent(nodes));
  const root = $derived<FolderNode>(
    nodes.find((n) => n.path === '') ?? { path: '', name: folder.display_name, depth: 0, media_count: 0, total_count: 0 },
  );
  const fmt = $derived(new Intl.NumberFormat(app.locale));
</script>

{#snippet item(node: FolderNode)}
  {@const kids = children.get(node.path) ?? []}
  {@const open = app.expanded.has(`${folder.id}:${node.path}`)}
  {@const current = app.isCurrent(folder.id, node.path)}
  {@const name = node.path === '' ? folder.display_name : node.name}
  <li>
    <div class="row" class:current style:padding-left="{node.depth * 14}px">
      {#if kids.length > 0}
        <button
          class="toggle"
          type="button"
          aria-expanded={open}
          aria-label={app.t(open ? 'sidebar.collapse' : 'sidebar.expand', { folder: name })}
          onclick={() => app.toggleExpanded(folder.id, node.path)}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" class:open>
            <path d="M3 1.5L7 5L3 8.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
          </svg>
        </button>
      {:else}
        <span class="toggle-space"></span>
      {/if}
      <button
        class="name"
        type="button"
        aria-current={current ? 'page' : undefined}
        title={node.path === '' ? folder.location : `${folder.location}/${node.path}`}
        onclick={() => void app.showFolder(folder.id, node.path)}
      >
        <Icon
          name={node.path === '' && folder.availability === 'offline'
            ? 'offline'
            : node.path === '' && folder.provider === 's3'
              ? 'cloud'
              : 'folder'}
          size={16}
        />
        <span class="label">{name}</span>
        <span class="count">{fmt.format(node.total_count)}</span>
      </button>
      {#if node.path === ''}
        <button
          class="icon-button rescan"
          type="button"
          disabled={busy}
          aria-label={app.t('sidebar.rescan', { folder: folder.display_name })}
          title={app.t('sidebar.rescan', { folder: folder.display_name })}
          onclick={() => void app.scan(folder.id)}
        >
          <Icon name="refresh" size={15} />
        </button>
        <button
          class="icon-button rescan"
          class:active={hasRules}
          type="button"
          aria-label={app.t('sidebar.rules', { folder: folder.display_name })}
          title={hasRules ? app.t('sidebar.hasRules') : app.t('sidebar.rules', { folder: folder.display_name })}
          onclick={() => onRules(folder)}
        >
          <Icon name="filter" size={15} />
        </button>
      {/if}
    </div>
    {#if node.path === ''}
      <div class="meta" style:padding-left="38px">
        <span class="path" title={folder.location}>{folder.location}</span>
        <span>
          {#if folder.availability === 'offline'}<strong class="offline">{app.t('sidebar.offline')}</strong> ·
          {/if}{folder.access_mode === 'read_write' ? app.t('sidebar.managed') : app.t('sidebar.readOnly')} ·
          {folder.last_scan_at
            ? app.t('sidebar.lastScan', { time: formatTimestamp(app.locale, folder.last_scan_at) })
            : app.t('sidebar.neverScanned')}
        </span>
      </div>
    {/if}
    {#if open && kids.length > 0}
      <ul>
        {#each kids as kid (kid.path)}
          {@render item(kid)}
        {/each}
      </ul>
    {/if}
  </li>
{/snippet}

<ul class="tree">
  {@render item(root)}
</ul>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    display: flex;
    align-items: center;
    border-radius: var(--radius-small);
  }
  .row:hover {
    background: var(--surface-2);
  }
  .row.current {
    background: var(--accent-soft);
  }
  .toggle,
  .toggle-space {
    flex: none;
    width: 20px;
    height: 28px;
  }
  .toggle {
    display: grid;
    place-items: center;
    border: 0;
    padding: 0;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .toggle svg {
    transition: transform 0.12s ease;
  }
  .toggle svg.open {
    transform: rotate(90deg);
  }
  .name {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 28px;
    padding: 0 6px 0 2px;
    border: 0;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }
  .name :global(svg) {
    flex: none;
    color: var(--muted);
  }
  .current .name {
    font-weight: 600;
  }
  .current .name :global(svg) {
    color: var(--accent);
  }
  .label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    color: var(--muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .rescan {
    width: 28px;
    height: 28px;
  }
  /* Touch screens (UX-08): targets of 40px. */
  @media (pointer: coarse) {
    .rescan {
      width: 40px;
      height: 40px;
    }
    .toggle,
    .toggle-space {
      width: 32px;
      height: 40px;
    }
  }
  .rescan.active {
    color: var(--accent);
  }
  .meta {
    display: grid;
    padding-right: var(--space-2);
    padding-bottom: var(--space-2);
    font-size: 12px;
    color: var(--muted);
  }
  .path {
    font-family: var(--mono);
    font-size: 11px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .offline {
    color: var(--danger);
    font-weight: 600;
  }
</style>
