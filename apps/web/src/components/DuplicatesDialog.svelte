<script lang="ts">
  // Bit-identical duplicates (LIB-03.5): groups of media with the same content
  // side by side with resolution, capture time, location and organisation.
  // Nothing happens without a decision; the others go to the trash (restorable,
  // files stay where they are). A group can also be marked as intended.
  import type { AssetDetail, DuplicateDecision, DuplicateGroup } from '../lib/api-types';
  import { thumbnailUrl } from '../lib/api';
  import { formatBytes, formatCapture } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  const PAGE = 20;

  let dialog: Dialog;
  let ignoredView = $state(false);
  let groups = $state.raw<DuplicateGroup[]>([]);
  let cursor = $state<string | null>(null);
  let keep = $state<Record<string, string>>({});
  let merge = $state(true);
  let busy = $state(false);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let request = 0;
  let failed = $state<Record<string, boolean>>({});

  const summary = $derived(app.duplicates);

  export async function open() {
    ignoredView = false;
    merge = true;
    dialog.open();
    await reload();
  }

  async function reload() {
    groups = [];
    cursor = null;
    keep = {};
    await load();
  }

  async function load() {
    const library = app.libraryId;
    if (!library) return;
    const id = ++request;
    loading = true;
    error = null;
    try {
      const page = await app.api.duplicates(library, cursor, PAGE, ignoredView);
      if (id !== request) return;
      groups = [...groups, ...page.groups];
      cursor = page.next_cursor ?? null;
      for (const g of page.groups) keep[g.sha256] ??= g.suggested;
    } catch (err) {
      if (id === request) error = app.describeError(err);
    } finally {
      if (id === request) loading = false;
    }
  }

  function decision(group: DuplicateGroup): DuplicateDecision {
    const kept = keep[group.sha256] ?? group.suggested;
    return {
      sha256: group.sha256,
      keep: kept,
      trash: group.assets.map((a) => a.id).filter((id) => id !== kept),
    };
  }

  async function resolve(selected: DuplicateGroup[]) {
    const library = app.libraryId;
    if (!library || selected.length === 0) return;
    busy = true;
    error = null;
    try {
      const decisions = selected.map(decision);
      const result = await app.api.resolveDuplicates(library, decisions, merge);
      const done = new Set(decisions.map((d) => d.sha256).filter((sha) => !result.stale.includes(sha)));
      groups = groups.filter((g) => !done.has(g.sha256));
      app.notice = app.tp('duplicates.resolved', result.trashed);
      if (result.stale.length > 0) error = app.tp('duplicates.stale', result.stale.length);
      await app.afterDuplicatesResolved(decisions.flatMap((d) => [d.keep, ...d.trash]));
      if (result.stale.length > 0 || (groups.length === 0 && cursor)) await reload();
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  async function setIgnored(group: DuplicateGroup, ignored: boolean) {
    const library = app.libraryId;
    if (!library) return;
    busy = true;
    error = null;
    try {
      await app.api.ignoreDuplicates(library, group.sha256, ignored);
      groups = groups.filter((g) => g.sha256 !== group.sha256);
      await app.loadDuplicateSummary();
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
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

<Dialog bind:this={dialog} title={app.t('duplicates.title')} wide>
  <p class="intro">{app.t('duplicates.intro')}</p>
  {#if summary}
    <p class="totals">
      {#if summary.groups > 0}
        {app.tp('duplicates.summary', summary.groups, {
          extra: summary.extra,
          size: formatBytes(app.locale, summary.extra_bytes),
        })}
      {:else}
        {app.t('duplicates.none')}
      {/if}
    </p>
  {/if}
  <div class="bar">
    <div class="filters" role="group" aria-label={app.t('duplicates.title')}>
      <button class="chip" class:on={!ignoredView} type="button" aria-pressed={!ignoredView} onclick={() => switchView(false)}
        >{app.t('duplicates.open')}</button
      >
      <button class="chip" class:on={ignoredView} type="button" aria-pressed={ignoredView} onclick={() => switchView(true)}
        >{app.t('duplicates.ignored')}{summary && summary.ignored > 0 ? ` (${summary.ignored})` : ''}</button
      >
    </div>
    {#if !ignoredView}
      <label class="merge">
        <input type="checkbox" bind:checked={merge} />
        {app.t('duplicates.merge')}
      </label>
    {/if}
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#each groups as group (group.sha256)}
    <section class="group" aria-label={app.tp('duplicates.groupLabel', group.assets.length, { size: formatBytes(app.locale, group.size_bytes) })}>
      <header>
        <strong>{app.tp('duplicates.groupLabel', group.assets.length, { size: formatBytes(app.locale, group.size_bytes) })}</strong>
        {#if ignoredView}
          <button class="button" type="button" disabled={busy} onclick={() => void setIgnored(group, false)}
            >{app.t('duplicates.unignore')}</button
          >
        {:else}
          <button class="button" type="button" disabled={busy} onclick={() => void setIgnored(group, true)}
            >{app.t('duplicates.ignore')}</button
          >
          <button class="button primary" type="button" disabled={busy} onclick={() => void resolve([group])}
            >{app.tp('duplicates.apply', group.assets.length - 1)}</button
          >
        {/if}
      </header>
      <div class="assets">
        {#each group.assets as asset (asset.id)}
          {@const kept = (keep[group.sha256] ?? group.suggested) === asset.id}
          <label class="asset" class:kept={kept && !ignoredView} class:dropped={!kept && !ignoredView}>
            <div class="thumb">
              {#if failed[asset.id]}
                <Icon name="image" size={22} />
              {:else}
                <img
                  src={thumbnailUrl(asset.id, asset.edit)}
                  alt=""
                  loading="lazy"
                  decoding="async"
                  onerror={() => (failed[asset.id] = true)}
                />
              {/if}
            </div>
            <div class="facts">
              {#if !ignoredView}
                <span class="choice">
                  <input
                    type="radio"
                    name={`keep-${group.sha256}`}
                    value={asset.id}
                    checked={kept}
                    onchange={() => (keep[group.sha256] = asset.id)}
                  />
                  {kept ? app.t('duplicates.keep') : app.t('duplicates.toTrash')}
                  {#if asset.id === group.suggested}<span class="badge">{app.t('duplicates.suggested')}</span>{/if}
                </span>
              {/if}
              <span class="path" title={place(asset)}><bdi>{place(asset)}</bdi></span>
              {#if asset.locations.length > 1}
                <span class="muted">{app.tp('duplicates.moreLocations', asset.locations.length - 1)}</span>
              {/if}
              <span class="muted">
                {formatCapture(app.locale, asset.capture_local, 'short')}
                {#if asset.width && asset.height}· {asset.width} × {asset.height}{/if}
              </span>
              <span class="muted">
                {#if !asset.available}
                  <Icon name="offline" size={13} />
                  {asset.locations.every((l) => l.presence === 'missing')
                    ? app.t('duplicates.missing')
                    : app.t('duplicates.offline')}
                {/if}
                {#if asset.locations.some((l) => l.access_mode === 'read_write')}{app.t('sidebar.managed')}{/if}
              </span>
              {#if organisation(asset).length > 0}
                <span class="org">{organisation(asset).join(' · ')}</span>
              {/if}
            </div>
          </label>
        {/each}
      </div>
    </section>
  {:else}
    {#if !loading}
      <p class="muted">{ignoredView ? app.t('duplicates.noneIgnored') : app.t('duplicates.none')}</p>
    {/if}
  {/each}

  {#if loading}<p class="muted" role="status">{app.t('common.loading')}</p>{/if}
  <div class="actions">
    {#if cursor && !loading}
      <button class="button" type="button" onclick={() => void load()}>{app.t('duplicates.more')}</button>
    {/if}
    {#if !ignoredView && groups.length > 1}
      <button class="button primary" type="button" disabled={busy} onclick={() => void resolve(groups)}
        >{app.tp('duplicates.applyAll', groups.length)}</button
      >
    {/if}
  </div>
  <p class="note">{app.t('duplicates.note')}</p>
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
  .merge {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: 13px;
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
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: var(--space-3);
  }
  .asset {
    display: grid;
    grid-template-columns: 72px 1fr;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    cursor: pointer;
    min-width: 0;
  }
  .asset.kept {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .asset.dropped .thumb {
    opacity: 0.6;
  }
  .thumb {
    width: 72px;
    height: 72px;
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
    object-fit: cover;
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
  .badge {
    font-weight: 400;
    font-size: 11px;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--surface);
    color: var(--muted);
  }
  /* Cut at the start: the folder near the file tells copies apart. */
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
    gap: var(--space-2);
  }
  .actions:empty {
    display: none;
  }
</style>
