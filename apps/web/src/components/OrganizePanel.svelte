<script lang="ts">
  // Rating, favourite, pick/reject and tags of the focused medium, or of the
  // whole selection. Every change goes through app.change (revisions,
  // confirmation for large selections, conflicts).
  import type { AssetDetail, Flag } from '../lib/api-types';
  import { albumTree } from '../lib/albums';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  /** The focused medium, or null for a selection of several. */
  let { single }: { single: AssetDetail | null } = $props();

  let tagInput = $state('');
  let albumChoice = $state('');
  const albumOptions = $derived(albumTree(app.albums));
  const inAlbums = $derived(
    (single?.albums ?? []).map((id) => app.album(id)).filter((a) => a !== undefined),
  );
  const shownAlbum = $derived(app.view.kind === 'album' ? app.album(app.view.album) : undefined);
  const isCover = $derived(!!single && shownAlbum?.cover_chosen === true && shownAlbum.cover_id === single.id);
  const listId = `tags-${Math.random().toString(36).slice(2)}`;
  const rating = $derived(single?.rating ?? null);
  const favorite = $derived(single ? single.favorite : null);
  const flag = $derived<Flag | null>(single?.flag ?? null);

  function setRating(n: number) {
    void app.change({ rating: rating === n ? 0 : n });
  }

  function addTag() {
    const tag = tagInput.trim();
    if (!tag) return;
    tagInput = '';
    void app.change({ add_tags: [tag] });
  }

  function removeTag(tag: string) {
    void app.change({ remove_tags: [tag] });
  }

  function removeTypedTag() {
    const tag = tagInput.trim();
    if (!tag) return;
    tagInput = '';
    removeTag(tag);
  }
  // Viewers set their own stars and favourites; flags, tags and albums
  // belong to the library (ADR 0056).
  const canChange = $derived(app.can('change'));
</script>

<fieldset class="organize" disabled={!app.can('view')}>
  <div class="row">
    <span class="label" id="{listId}-rating">{app.t('rating.label')}</span>
    <div class="stars" role="group" aria-labelledby="{listId}-rating">
      {#each [1, 2, 3, 4, 5] as n (n)}
        <button
          type="button"
          class="star"
          class:on={rating !== null && n <= rating}
          aria-pressed={rating !== null ? n <= rating : undefined}
          aria-label={app.tp('rating.stars', n)}
          title={app.tp('rating.stars', n)}
          onclick={() => setRating(n)}
        >
          <Icon name="star" size={18} />
        </button>
      {/each}
      {#if rating}
        <button type="button" class="link" onclick={() => void app.change({ rating: 0 })}>{app.t('rating.clear')}</button>
      {/if}
    </div>
  </div>

  <div class="row">
    <button
      type="button"
      class="toggle"
      class:on={favorite === true}
      aria-pressed={favorite ?? undefined}
      onclick={() => void app.change({ favorite: favorite === null ? !app.targetsAllFavorite() : !favorite })}
    >
      <Icon name="heart" size={16} />
      {app.t('favorite.label')}
    </button>
    <div class="segmented" role="group" aria-label={app.t('flag.label')}>
      {#each ['pick', 'none', 'reject'] as const as f (f)}
        <button
          type="button"
          class:on={flag === f}
          aria-pressed={flag !== null ? flag === f : undefined}
          disabled={!canChange}
          onclick={() => void app.change({ flag: f })}>{app.t(`flag.${f}`)}</button
        >
      {/each}
    </div>
  </div>

  <div class="tags">
    <span class="label">{app.t('tags.label')}</span>
    {#if single}
      {#if single.tags.length === 0}
        <p class="hint">{app.t('tags.none')}</p>
      {:else}
        <ul>
          {#each single.tags as tag (tag)}
            <li>
              <button type="button" class="chip-link" onclick={() => void app.showTag(tag)}>{tag}</button>
              <button type="button" class="remove" disabled={!canChange} aria-label={app.t('tags.remove', { tag })} onclick={() => removeTag(tag)}>
                <Icon name="close" size={12} />
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        addTag();
      }}
    >
      <input
        type="text"
        bind:value={tagInput}
        list={listId}
        placeholder={app.t('tags.placeholder')}
        aria-label={app.t('tags.add')}
        maxlength="300"
        disabled={!canChange}
      />
      <button class="button small" type="submit" disabled={!canChange || !tagInput.trim()}>{app.t('tags.add')}</button>
      {#if !single}
        <button class="button quiet small" type="button" disabled={!canChange || !tagInput.trim()} onclick={removeTypedTag}>
          {app.t('tags.removeFromAll')}
        </button>
      {/if}
      <datalist id={listId}>
        {#each app.tags as tag (tag.path)}
          <option value={tag.path}></option>
        {/each}
      </datalist>
    </form>
  </div>
  <div class="tags">
    <span class="label">{app.t('album.inAlbums')}</span>
    {#if single}
      {#if inAlbums.length === 0}
        <p class="hint">{app.t('album.none')}</p>
      {:else}
        <ul>
          {#each inAlbums as album (album.id)}
            <li class="album-chip">
              <button type="button" class="chip-link" onclick={() => void app.showAlbum(album.id)}>{album.name}</button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
    {#if app.albums.some((a) => a.kind === 'album')}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          if (albumChoice) void app.addToAlbum(albumChoice);
        }}
      >
        <select bind:value={albumChoice} aria-label={app.t('album.addTo')} disabled={!canChange}>
          <option value="">{app.t('album.choose')}</option>
          {#each albumOptions as { album, depth } (album.id)}
            <option value={album.id} disabled={album.kind === 'folder'}
              >{'\u00a0\u00a0'.repeat(depth)}{album.name}</option
            >
          {/each}
        </select>
        <button class="button small" type="submit" disabled={!canChange || !albumChoice}>{app.t('album.addTo')}</button>
      </form>
    {/if}
    {#if shownAlbum}
      <button class="button quiet small remove-album" type="button" disabled={!canChange} onclick={() => void app.removeFromAlbum()}>
        {app.t('album.removeHere')}
      </button>
      {#if single}
        {#if isCover}
          <p class="hint cover-state"><Icon name="album" size={13} />{app.t('album.isCover')}</p>
          <button class="button quiet small" type="button" disabled={!canChange} onclick={() => void app.setAlbumCover(null)}>
            {app.t('album.resetCover')}
          </button>
        {:else}
          <button class="button quiet small" type="button" disabled={!canChange} onclick={() => void app.setAlbumCover(single.id)}>
            {app.t('album.useAsCover')}
          </button>
        {/if}
      {/if}
    {/if}
  </div>
  {#if shownAlbum && app.order === 'manual'}
    <div class="tags album-order" role="group" aria-label={app.t('album.order')}>
      <span class="label">{app.t('album.order')}</span>
      <div class="row">
        <button class="button small" type="button" disabled={!canChange} onclick={() => void app.moveInAlbum(0)}>{app.t('album.moveStart')}</button>
        <button class="button small" type="button" disabled={!canChange} onclick={() => void app.moveInAlbum(null)}>{app.t('album.moveEnd')}</button>
      </div>
      <p class="hint">{app.t('album.orderHint')}</p>
    </div>
  {/if}
  <div class="row trash-actions">
    {#if app.view.kind === 'trash'}
      <button class="button small" type="button" disabled={!app.can('delete')} onclick={() => void app.restoreFromTrash()}>
        <Icon name="restore" size={14} />{app.t('trash.restore')}
      </button>
      <button class="button quiet small danger-text" type="button" disabled={!app.can('purge')} onclick={() => app.askPurge()}>
        {app.t('trash.purge')}
      </button>
    {:else}
      <button class="button small" type="button" onclick={() => app.exportPhotos()}>
        <Icon name="export" size={14} />{app.t('photoExport.open')}
      </button>
      {#if app.targetsVideos}
        <button class="button small" type="button" onclick={() => app.exportVideos()}>
          <Icon name="export" size={14} />{app.t('videoExport.open')}
        </button>
      {/if}
      <button class="button small" type="button" disabled={!canChange} onclick={() => app.choosePreset()}>
        {app.t('presets.applyMany')}
      </button>
      {#if single?.offline.pinned}
        <button class="button small" type="button" disabled={!app.can('storage')} onclick={() => void app.pinOffline(false)}>
          {app.t('offline.stop')}
        </button>
      {:else}
        <button class="button small" type="button" disabled={!app.can('storage')} onclick={() => void app.pinOffline(true)}>
          {app.t('offline.keep')}
        </button>
        {#if !single}
          <button class="button quiet small" type="button" disabled={!app.can('storage')} onclick={() => void app.pinOffline(false)}>
            {app.t('offline.stop')}
          </button>
        {/if}
      {/if}
      {#if app.managedFolders.length > 0}
        <button class="button small" type="button" disabled={!app.can('storage')} onclick={() => app.transfer()}>
          <Icon name="cloud" size={14} />{app.t('transfer.open')}
        </button>
      {/if}
      <button class="button quiet small" type="button" disabled={!app.can('delete')} onclick={() => app.askTrash()}>
        <Icon name="trash" size={14} />{app.t('trash.move')}
      </button>
    {/if}
  </div>
  <p class="hint">{app.t('details.shortcuts')}</p>
</fieldset>

<style>
  .trash-actions .button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .danger-text {
    color: var(--danger);
  }
  .organize {
    min-width: 0;
    border-width: 0 0 1px;
    padding-top: 0;
    padding-inline: 0;
    margin-inline: 0;
    display: grid;
    gap: var(--space-3);
    padding-bottom: var(--space-4);
    margin-bottom: var(--space-3);
    border-bottom: 1px solid var(--border);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .label {
    color: var(--muted);
    font-size: 12px;
    width: 100%;
  }
  .stars {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .star {
    border: 0;
    background: transparent;
    padding: 2px;
    color: var(--border-strong, var(--muted));
    cursor: pointer;
    border-radius: var(--radius-small);
  }
  .star.on {
    color: #e0a100;
  }
  .star.on :global(svg) {
    fill: currentColor;
  }
  .link {
    border: 0;
    background: transparent;
    color: var(--muted);
    font-size: 12px;
    text-decoration: underline;
    cursor: pointer;
  }
  .toggle,
  .segmented button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: 28px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
  }
  .toggle {
    border-radius: var(--radius-small);
  }
  .toggle.on {
    color: #d6336c;
    border-color: currentColor;
  }
  .toggle.on :global(svg) {
    fill: currentColor;
  }
  .segmented {
    display: inline-flex;
  }
  .segmented button + button {
    border-left: 0;
  }
  .segmented button:first-child {
    border-radius: var(--radius-small) 0 0 var(--radius-small);
  }
  .segmented button:last-child {
    border-radius: 0 var(--radius-small) var(--radius-small) 0;
  }
  .segmented button.on {
    background: var(--accent-soft);
    font-weight: 600;
  }
  .tags {
    display: grid;
    gap: var(--space-2);
  }
  .tags ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  .tags li {
    display: inline-flex;
    align-items: center;
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 0 2px 0 8px;
    font-size: 12.5px;
  }
  .chip-link {
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    cursor: pointer;
    padding: 2px 0;
  }
  .remove {
    border: 0;
    background: transparent;
    color: var(--muted);
    display: inline-grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 999px;
    cursor: pointer;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  select {
    flex: 1;
    min-width: 120px;
    min-height: 28px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
  .album-chip {
    padding-right: 8px !important;
  }
  .remove-album {
    justify-self: start;
  }
  input {
    flex: 1;
    min-width: 120px;
    min-height: 28px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
  .small {
    min-height: 28px;
    padding: 0 var(--space-2);
    font-size: 12.5px;
  }
  .hint {
    margin: 0;
    color: var(--muted);
    font-size: 11.5px;
  }
  .cover-state {
    display: flex;
    align-items: center;
    gap: 4px;
  }
</style>
