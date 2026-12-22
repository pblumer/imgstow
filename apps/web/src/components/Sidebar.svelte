<script lang="ts">
  import { albumTree } from '../lib/albums';
  import { thumbnailUrl } from '../lib/api';
  import type { Album, AlbumKind, SmartAlbum, StorageRoot } from '../lib/api-types';
  import { tagTree } from '../lib/organize';
  import { app } from '../lib/state.svelte';
  import FolderTree from './FolderTree.svelte';
  import Icon from './Icon.svelte';

  let {
    onAddFolder,
    onAddS3,
    onImport,
    onDuplicates,
    onSimilar,
    onExport,
    onNewAlbum,
    onEditAlbum,
    onNewSmartAlbum,
    onEditSmartAlbum,
    onFolderRules,
  }: {
    onAddFolder: () => void;
    onAddS3: () => void;
    onImport: () => void;
    onDuplicates: () => void;
    onSimilar: () => void;
    onExport: () => void;
    onNewAlbum: (kind: AlbumKind, parent: string | null) => void;
    onEditAlbum: (album: Album) => void;
    onNewSmartAlbum: () => void;
    onEditSmartAlbum: (smart: SmartAlbum) => void;
    onFolderRules: (folder: StorageRoot) => void;
  } = $props();

  const busyFolders = $derived(new Set(app.activeJobs.map((j) => j.storage_root_id)));
  const missingTools = $derived((app.system?.tools ?? []).filter((t) => !t.available));
  const tags = $derived(tagTree(app.tags));
  /** Album tree without the contents of collapsed folders. */
  /** Covers without a thumbnail fall back to the album icon. */
  let brokenCovers = $state(new Set<string>());
  const albums = $derived.by(() => {
    const visible = [];
    let hiddenBelow = Infinity;
    for (const node of albumTree(app.albums)) {
      if (node.depth > hiddenBelow) continue;
      hiddenBelow = Infinity;
      visible.push(node);
      if (node.album.kind === 'folder' && app.collapsedAlbums.has(node.album.id)) hiddenBelow = node.depth;
    }
    return visible;
  });
  const favoritesView = $derived(app.view.kind === 'all' && app.mark === 'favorite');
</script>

<nav class="sidebar" id="sidebar" aria-label={app.t('sidebar.label')}>
  <section>
    <h2>{app.t('sidebar.library')}</h2>
    <button
      class="item"
      class:current={app.view.kind === 'all' && !favoritesView}
      type="button"
      aria-current={app.view.kind === 'all' && !favoritesView ? 'page' : undefined}
      onclick={() => void app.showAll()}
    >
      <Icon name="image" size={16} />
      {app.t('sidebar.allMedia')}
    </button>
    <button
      class="item"
      class:current={favoritesView}
      type="button"
      aria-current={favoritesView ? 'page' : undefined}
      onclick={() => void app.showFavorites()}
    >
      <Icon name="heart" size={16} />
      {app.t('sidebar.favorites')}
    </button>
    <button
      class="item"
      class:current={app.view.kind === 'map' || app.view.kind === 'place'}
      type="button"
      aria-current={app.view.kind === 'map' ? 'page' : undefined}
      onclick={() => app.showMap()}
    >
      <Icon name="map" size={16} />
      {app.t('sidebar.map')}
    </button>
    <button
      class="item"
      class:current={app.view.kind === 'trash'}
      type="button"
      aria-current={app.view.kind === 'trash' ? 'page' : undefined}
      onclick={() => void app.showTrash()}
    >
      <Icon name="trash" size={16} />
      <span class="name">{app.t('sidebar.trash')}</span>
      {#if app.trashCount > 0}<span class="count">{app.trashCount}</span>{/if}
    </button>
    {#if app.duplicates && (app.duplicates.groups > 0 || app.duplicates.ignored > 0)}
      <button class="item" type="button" onclick={onDuplicates}>
        <Icon name="duplicate" size={16} />
        <span class="name">{app.t('sidebar.duplicates')}</span>
        {#if app.duplicates.groups > 0}<span class="count">{app.duplicates.groups}</span>{/if}
      </button>
    {/if}
    <button class="item" type="button" onclick={onSimilar}>
      <Icon name="similar" size={16} />
      <span class="name">{app.t('sidebar.similar')}</span>
    </button>
  </section>
  <section>
    <div class="heading">
      <h2>{app.t('sidebar.albums')}</h2>
      {#if app.can('create')}
      <button
        class="icon-button small"
        type="button"
        title={app.t('album.newFolder')}
        aria-label={app.t('album.newFolder')}
        onclick={() => onNewAlbum('folder', null)}
      >
        <Icon name="folder-plus" size={15} />
      </button>
      <button
        class="icon-button small"
        type="button"
        title={app.t('album.new')}
        aria-label={app.t('album.new')}
        onclick={() => onNewAlbum('album', null)}
      >
        <Icon name="plus" size={15} />
      </button>
      {/if}
    </div>
    {#if albums.length === 0}
      <p class="hint">{app.t('sidebar.noAlbums')}</p>
    {:else}
      <ul class="albums">
        {#each albums as { album, depth } (album.id)}
          {@const current = app.view.kind === 'album' && app.view.album === album.id}
          {@const collapsed = app.collapsedAlbums.has(album.id)}
          <li class="row" style:padding-left="{depth * 14}px">
            {#if album.kind === 'folder'}
              <button
                class="item"
                type="button"
                aria-expanded={!collapsed}
                aria-label={app.t('album.expand', { name: album.name })}
                onclick={() => app.toggleAlbumFolder(album.id)}
              >
                <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" class="chevron" class:open={!collapsed}>
                  <path d="M3 1.5L7 5L3 8.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
                </svg>
                <Icon name="folder" size={15} />
                <span class="name">{album.name}</span>
              </button>
            {:else}
              <button
                class="item"
                class:current
                type="button"
                aria-current={current ? 'page' : undefined}
                onclick={() => void app.showAlbum(album.id)}
              >
                {#if album.cover_id && !brokenCovers.has(album.cover_id)}
                  {@const cover = album.cover_id}
                  <img
                    class="cover"
                    src={thumbnailUrl(cover)}
                    alt=""
                    loading="lazy"
                    decoding="async"
                    onerror={() => (brokenCovers = new Set([...brokenCovers, cover]))}
                  />
                {:else}
                  <Icon name="album" size={15} />
                {/if}
                <span class="name">{album.name}</span>
                <span class="count">{album.count}</span>
              </button>
            {/if}
            {#if app.can('change')}
            <button
              class="icon-button small more"
              type="button"
              title={app.t('album.edit', { name: album.name })}
              aria-label={app.t('album.edit', { name: album.name })}
              onclick={() => onEditAlbum(album)}
            >
              <Icon name="more" size={15} />
            </button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
  <section>
    <div class="heading">
      <h2>{app.t('sidebar.smartAlbums')}</h2>
      {#if app.can('create')}
      <button
        class="icon-button small"
        type="button"
        title={app.t('smart.new')}
        aria-label={app.t('smart.new')}
        onclick={onNewSmartAlbum}
      >
        <Icon name="plus" size={15} />
      </button>
      {/if}
    </div>
    {#if app.smartAlbums.length === 0}
      <p class="hint">{app.t('sidebar.noSmartAlbums')}</p>
    {:else}
      <ul class="albums">
        {#each app.smartAlbums as smart (smart.id)}
          {@const current = app.view.kind === 'smart' && app.view.smart === smart.id}
          <li class="row">
            <button
              class="item"
              class:current
              type="button"
              aria-current={current ? 'page' : undefined}
              onclick={() => void app.showSmartAlbum(smart.id)}
            >
              <Icon name="smart" size={15} />
              <span class="name">{smart.name}</span>
            </button>
            <button
              class="icon-button small more"
              type="button"
              title={app.t('album.edit', { name: smart.name })}
              aria-label={app.t('album.edit', { name: smart.name })}
              onclick={() => onEditSmartAlbum(smart)}
            >
              <Icon name="more" size={15} />
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
  <section>
    <h2>{app.t('sidebar.tags')}</h2>
    {#if tags.length === 0}
      <p class="hint">{app.t('sidebar.noTags')}</p>
    {:else}
      <ul class="tags">
        {#each tags as node (node.path)}
          {@const current = app.view.kind === 'tag' && app.view.tag.toLowerCase() === node.path.toLowerCase()}
          <li style:padding-left="{node.depth * 14}px">
            <button
              class="item"
              class:current
              type="button"
              aria-current={current ? 'page' : undefined}
              onclick={() => void app.showTag(node.path)}
            >
              <Icon name="tag" size={14} />
              <span class="name">{node.name}</span>
              {#if node.count !== null}<span class="count">{node.count}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
  <section>
    <h2>{app.t('sidebar.folders')}</h2>
    {#each app.folders as folder (folder.id)}
      <FolderTree {folder} busy={busyFolders.has(folder.id)} onRules={onFolderRules} />
    {/each}
    {#if app.can('storage')}
    <button class="button quiet add" type="button" onclick={onAddFolder}>
      <Icon name="plus" size={16} />
      {app.t('sidebar.addFolder')}
    </button>
    <button class="button quiet add" type="button" onclick={onAddS3}>
      <Icon name="cloud" size={16} />
      {app.t('sidebar.addS3')}
    </button>
    {/if}
    {#if app.can('import')}
    <button class="button quiet add" type="button" onclick={onImport}>
      <Icon name="import" size={16} />
      {app.t('import.open')}
    </button>
    {/if}
    <button class="button quiet add" type="button" onclick={onExport}>
      <Icon name="export" size={16} />
      {app.t('export.open')}
    </button>
    {#if app.managedFolders.length > 0 && app.can('storage')}
      <button class="button quiet add" type="button" onclick={() => app.transfer(true)}>
        <Icon name="cloud" size={16} />
        {app.t('transfer.openAll')}
      </button>
    {/if}
  </section>
  {#if missingTools.length > 0}
    <section class="tools" role="status">
      <h2>{app.t('sidebar.tools')}</h2>
      {#each missingTools as tool (tool.name)}
        <p>
          <Icon name="warning" size={14} />
          {tool.name === 'vipsthumbnail' || tool.name === 'ffmpeg'
            ? app.t(`sidebar.tool.${tool.name}`)
            : app.t('sidebar.toolMissing', { tool: tool.name })}
        </p>
      {/each}
      <p class="hint">{app.t('sidebar.toolsHint')}</p>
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
  .heading {
    display: flex;
    align-items: center;
    gap: 2px;
    margin-bottom: var(--space-2);
  }
  .heading h2 {
    flex: 1;
    margin-bottom: 0;
  }
  .small {
    width: 26px;
    height: 26px;
  }
  @media (pointer: coarse) {
    .small {
      width: 40px;
      height: 40px;
    }
  }
  .albums {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    display: flex;
    align-items: center;
  }
  .row .item {
    flex: 1;
    min-width: 0;
  }
  .albums .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chevron {
    flex: none;
    color: var(--muted);
    transition: transform 0.12s;
  }
  .chevron.open {
    transform: rotate(90deg);
  }
  .more {
    opacity: 0;
  }
  .row:hover .more,
  .more:focus-visible {
    opacity: 1;
  }
  @media (hover: none) {
    .more {
      opacity: 1;
    }
  }
  .tags {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .tags .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    color: var(--muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .hint {
    margin: 0;
    padding: 0 var(--space-2);
    color: var(--muted);
    font-size: 12.5px;
  }
  .add {
    margin-top: var(--space-2);
    color: var(--muted);
  }
  .tools p {
    margin: 0 0 var(--space-1);
    padding: 0 var(--space-2);
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    color: var(--warning);
    font-size: 12.5px;
  }
  .tools p :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .tools p.hint {
    color: var(--muted);
  }
  .cover {
    width: 18px;
    height: 18px;
    flex: none;
    border-radius: 3px;
    object-fit: cover;
  }
</style>
