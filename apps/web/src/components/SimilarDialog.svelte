<script lang="ts">
  // Similar photos (LIB-03.5, ADR 0039): groups of photos whose perceptual
  // hashes are close, side by side. Similar is not identical: nothing is
  // selected in advance and nothing happens without a decision. Chosen photos
  // go to the trash (restorable, files stay); a group can be marked as checked.
  import type { AssetDetail, SimilarGroup, SimilarLevel, SimilarSummary } from '../lib/api-types';
  import { thumbnailUrl } from '../lib/api';
  import { formatBytes, formatCapture } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  const PAGE = 20;

  let dialog: Dialog;
  let level = $state<SimilarLevel>('close');
  let ignoredView = $state(false);
  let summary = $state<SimilarSummary | null>(null);
  let groups = $state.raw<SimilarGroup[]>([]);
  let cursor = $state<string | null>(null);
  let chosen = $state<Record<string, boolean>>({});
  let busy = $state(false);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let failed = $state<Record<string, boolean>>({});
  let request = 0;
  let isOpen = false;
  let poll: ReturnType<typeof setTimeout> | null = null;

  export async function open() {
    ignoredView = false;
    isOpen = true;
    dialog.open();
    await reload();
  }

  function closed() {
    isOpen = false;
    if (poll) clearTimeout(poll);
    poll = null;
  }

  /** While photos are still being compared, the counts follow; the groups
   *  follow too unless something is ticked (a choice is never thrown away). */
  function follow() {
    if (poll) clearTimeout(poll);
    poll = null;
    if (!isOpen || !summary || summary.progress.pending === 0) return;
    poll = setTimeout(async () => {
      poll = null;
      const before = summary?.progress.hashed;
      await loadSummary();
      const untouched = !Object.values(chosen).some(Boolean);
      if (summary && summary.progress.hashed !== before && untouched && !busy) {
        groups = [];
        cursor = null;
        await load();
      }
      follow();
    }, 10_000);
  }

  async function reload() {
    groups = [];
    cursor = null;
    chosen = {};
    await Promise.all([loadSummary(), load()]);
  }

  async function loadSummary() {
    const library = app.libraryId;
    if (!library) return;
    try {
      summary = await app.api.similarSummary(library, level);
    } catch (err) {
      error = app.describeError(err);
    }
    if (!poll) follow();
  }

  async function load() {
    const library = app.libraryId;
    if (!library) return;
    const id = ++request;
    loading = true;
    error = null;
    try {
      const page = await app.api.similar(library, level, cursor, PAGE, ignoredView);
      if (id !== request) return;
      groups = [...groups, ...page.groups];
      cursor = page.next_cursor ?? null;
    } catch (err) {
      if (id === request) error = app.describeError(err);
    } finally {
      if (id === request) loading = false;
    }
  }

  function selected(group: SimilarGroup): string[] {
    return group.assets.filter((a) => chosen[a.id]).map((a) => a.id);
  }

  async function trash(group: SimilarGroup) {
    const library = app.libraryId;
    const ids = selected(group);
    if (!library || ids.length === 0 || ids.length >= group.total) return;
    busy = true;
    error = null;
    try {
      const result = await app.api.trash(library, ids);
      app.notice = app.tp('similar.trashed', result.changed);
      await app.afterDuplicatesResolved(ids);
      await reload();
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  async function setIgnored(group: SimilarGroup, ignored: boolean) {
    const library = app.libraryId;
    if (!library) return;
    busy = true;
    error = null;
    try {
      await app.api.ignoreSimilar(library, group.contents, ignored);
      groups = groups.filter((g) => g.key !== group.key);
      await loadSummary();
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  function switchLevel(next: SimilarLevel) {
    if (level === next) return;
    level = next;
    void reload();
  }

  function switchView(ignored: boolean) {
    if (ignoredView === ignored) return;
    ignoredView = ignored;
    void reload();
  }

  function place(asset: AssetDetail): string {
    const l = asset.locations[0];
    return l ? `${l.root_display_name}/${l.relative_path}` : '';
  }

  function organisation(asset: AssetDetail): string[] {
    const out: string[] = [];
    if (asset.rating > 0) out.push('★'.repeat(asset.rating));
    if (asset.favorite) out.push(app.t('duplicates.favorite'));
    if (asset.tags.length > 0) out.push(app.tp('duplicates.tags', asset.tags.length));
    if (asset.albums.length > 0) out.push(app.tp('duplicates.albums', asset.albums.length));
    return out;
  }
</script>

<Dialog bind:this={dialog} title={app.t('similar.title')} wide onclose={closed}>
  <p class="intro">{app.t('similar.intro')}</p>
  {#if summary}
    <p class="totals">
      {#if summary.groups > 0}
        {app.tp('similar.summary', summary.groups, { media: summary.media })}
      {:else}
        {app.t('similar.none')}
      {/if}
    </p>
    {#if summary.progress.pending > 0}
      <p class="muted" role="status">
        {app.tp('similar.pending', summary.progress.pending, { done: summary.progress.hashed })}
      </p>
    {/if}
    {#if summary.progress.failed > 0}
      <p class="muted">{app.tp('similar.failed', summary.progress.failed)}</p>
    {/if}
  {/if}
  <div class="bar">
    <div class="filters" role="group" aria-label={app.t('similar.level')}>
      <button class="chip" class:on={level === 'close'} type="button" aria-pressed={level === 'close'} onclick={() => switchLevel('close')}
        >{app.t('similar.close')}</button
      >
      <button class="chip" class:on={level === 'loose'} type="button" aria-pressed={level === 'loose'} onclick={() => switchLevel('loose')}
        >{app.t('similar.loose')}</button
      >
    </div>
    <button class="link" type="button" disabled={loading} onclick={() => void reload()}>{app.t('similar.refresh')}</button>
    <div class="filters" role="group" aria-label={app.t('similar.title')}>
      <button class="chip" class:on={!ignoredView} type="button" aria-pressed={!ignoredView} onclick={() => switchView(false)}
        >{app.t('duplicates.open')}</button
      >
      <button class="chip" class:on={ignoredView} type="button" aria-pressed={ignoredView} onclick={() => switchView(true)}
        >{app.t('similar.checked')}{summary && summary.ignored > 0 ? ` (${summary.ignored})` : ''}</button
      >
    </div>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#each groups as group (group.key)}
    {@const count = selected(group).length}
    <section class="group" aria-label={app.tp('similar.groupLabel', group.total)}>
      <header>
        <strong>{app.tp('similar.groupLabel', group.total)}</strong>
        {#if ignoredView}
          <button class="button" type="button" disabled={busy} onclick={() => void setIgnored(group, false)}
            >{app.t('duplicates.unignore')}</button
          >
        {:else}
          <button class="button" type="button" disabled={busy} onclick={() => void setIgnored(group, true)}
            >{app.t('similar.keepAll')}</button
          >
          <button
            class="button primary"
            type="button"
            disabled={busy || count === 0 || count >= group.total}
            title={count >= group.total ? app.t('similar.keepOne') : undefined}
            onclick={() => void trash(group)}>{app.tp('similar.trash', count)}</button
          >
        {/if}
      </header>
      <div class="assets">
        {#each group.assets as asset (asset.id)}
          <label class="asset" class:dropped={chosen[asset.id]}>
            <div class="thumb">
              {#if failed[asset.id]}
                <Icon name="image" size={28} />
              {:else}
                <img
                  src={thumbnailUrl(asset.id, asset.edit)}
                  alt={asset.file_name}
                  loading="lazy"
                  decoding="async"
                  onerror={() => (failed[asset.id] = true)}
                />
              {/if}
            </div>
            <div class="facts">
              {#if !ignoredView}
                <span class="choice">
                  <input type="checkbox" bind:checked={chosen[asset.id]} />
                  {app.t('similar.toTrash')}
                </span>
              {/if}
              <span class="path" title={place(asset)}><bdi>{place(asset)}</bdi></span>
              <span class="muted">
                {formatCapture(app.locale, asset.capture_local, 'short')}
                {#if asset.width && asset.height}· {asset.width} × {asset.height}{/if}
                {#if asset.locations[0]}· {formatBytes(app.locale, asset.locations[0].size_bytes)}{/if}
              </span>
              {#if !asset.available}
                <span class="muted"><Icon name="offline" size={13} /> {app.t('duplicates.offline')}</span>
              {/if}
              {#if organisation(asset).length > 0}
                <span class="org">{organisation(asset).join(' · ')}</span>
              {/if}
            </div>
          </label>
        {/each}
      </div>
      {#if group.total > group.assets.length}
        <p class="muted">{app.tp('similar.notShown', group.total - group.assets.length)}</p>
      {/if}
    </section>
  {:else}
    {#if !loading}
      <p class="muted">{ignoredView ? app.t('similar.noneChecked') : app.t('similar.none')}</p>
    {/if}
  {/each}

  {#if loading}<p class="muted" role="status">{app.t('common.loading')}</p>{/if}
  {#if cursor && !loading}
    <div class="actions">
      <button class="button" type="button" onclick={() => void load()}>{app.t('duplicates.more')}</button>
    </div>
  {/if}
  <p class="note">{app.t('similar.note')}</p>
</Dialog>

<style>
  p {
    margin: 0;
  }
  .intro {
    max-width: 70ch;
  }
  .totals {
    font-weight: 600;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .filters {
    display: flex;
    gap: var(--space-2);
  }
  .chip {
    border: 1px solid var(--border);
    background: transparent;
    border-radius: 999px;
    padding: 2px 10px;
    font: inherit;
    color: inherit;
    cursor: pointer;
  }
  .chip.on {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  .link {
    border: none;
    background: none;
    padding: 0;
    font: inherit;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
  }
  .group {
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    padding: var(--space-3);
    display: grid;
    gap: var(--space-3);
  }
  .group header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .group header strong {
    flex: 1;
  }
  .assets {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
    gap: var(--space-3);
  }
  .asset {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    cursor: pointer;
    min-width: 0;
  }
  .asset.dropped {
    border-color: var(--danger);
  }
  .asset.dropped .thumb {
    opacity: 0.55;
  }
  /* Large enough to compare the pictures themselves. */
  .thumb {
    aspect-ratio: 4 / 3;
    display: grid;
    place-items: center;
    color: var(--muted);
    background: var(--surface);
    border-radius: var(--radius-small);
    overflow: hidden;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .facts {
    display: grid;
    gap: 2px;
    min-width: 0;
    font-size: 12.5px;
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    font-weight: 600;
  }
  .path {
    direction: rtl;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .muted,
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
  .org {
    color: var(--accent);
  }
  .error {
    color: var(--danger);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
</style>
