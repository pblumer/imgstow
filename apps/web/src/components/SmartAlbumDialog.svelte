<script lang="ts">
  // Create a smart album from criteria, or rename it, change its rule or delete
  // it. A live count shows how many media the rule matches while editing.
  import type { Facets, MediaFormat, SmartAlbum } from '../lib/api-types';
  import {
    emptyDraft,
    formatLabel,
    invalidPeriod,
    isEmptyRule,
    sourceLabel,
    toDraft,
    toRule,
    type RuleDraft,
  } from '../lib/smart';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  let dialog: Dialog;
  let editing = $state<SmartAlbum | null>(null);
  let name = $state('');
  let draft = $state<RuleDraft>(emptyDraft());
  let facets = $state.raw<Facets>({ cameras: [], lenses: [], formats: [], import_sources: [] });
  let open = $state(false);
  let preview = $state<number | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let confirmDelete = $state(false);
  let tagChoice = $state('');

  const rule = $derived(toRule(draft));
  const ruleKey = $derived(JSON.stringify(rule));
  const empty = $derived(isEmptyRule(rule));
  const badPeriod = $derived(invalidPeriod(draft));
  const title = $derived(
    editing && confirmDelete
      ? app.t('smart.deleteTitle')
      : app.t(editing ? 'smart.editTitle' : 'smart.createTitle'),
  );

  /** Offered values: those in the library plus chosen ones no longer found. */
  const formats = $derived(withChosen(facets.formats.map((f) => f.format), draft.formats));
  const cameras = $derived(
    withChosen(
      facets.cameras.map((c) => c.model),
      draft.cameras,
    ),
  );
  const lenses = $derived(withChosen(facets.lenses.map((l) => l.value), draft.lenses));
  const importSources = $derived(withChosen(facets.import_sources.map((s) => s.source), draft.importSources));
  const counts = $derived({
    format: new Map<string, number>(facets.formats.map((f) => [f.format, f.count])),
    camera: new Map<string, number>(facets.cameras.map((c) => [c.model, c.count])),
    make: new Map<string, string>(facets.cameras.flatMap((c) => (c.make ? [[c.model, c.make] as const] : []))),
    lens: new Map<string, number>(facets.lenses.map((l) => [l.value, l.count])),
    source: new Map<string, number>(facets.import_sources.map((s) => [s.source, s.count])),
  });
  const tagChoices = $derived(app.tags.map((t) => t.path).filter((p) => !draft.tags.some((d) => d.toLowerCase() === p.toLowerCase())));

  function withChosen<T extends string>(offered: T[], chosen: T[]): T[] {
    return [...offered, ...chosen.filter((c) => !offered.includes(c))];
  }

  export function create() {
    editing = null;
    name = '';
    draft = emptyDraft();
    reset();
  }

  export function edit(smart: SmartAlbum) {
    editing = smart;
    name = smart.name;
    draft = toDraft(smart.rule);
    reset();
  }

  function reset() {
    error = null;
    busy = false;
    confirmDelete = false;
    tagChoice = '';
    preview = null;
    open = true;
    dialog.open();
    void loadFacets();
  }

  async function loadFacets() {
    try {
      facets = await app.facets();
    } catch {
      facets = { cameras: [], lenses: [], formats: [], import_sources: [] };
    }
  }

  // Live count, debounced; a stale answer is ignored.
  $effect(() => {
    const key = ruleKey;
    if (!open || empty || badPeriod) {
      preview = null;
      return;
    }
    const timer = setTimeout(async () => {
      const count = await app.previewRule(JSON.parse(key));
      if (key === ruleKey) preview = count;
    }, 300);
    return () => clearTimeout(timer);
  });

  function addTag() {
    if (tagChoice) draft.tags.push(tagChoice);
    tagChoice = '';
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (empty || badPeriod) return;
    busy = true;
    if (editing) {
      const newName = name.trim() !== editing.name ? name : undefined;
      const newRule = ruleKey !== JSON.stringify(toRule(toDraft(editing.rule))) ? rule : undefined;
      error =
        newName === undefined && newRule === undefined ? null : await app.updateSmartAlbum(editing, newName, newRule);
    } else {
      error = await app.createSmartAlbum(name, rule);
    }
    afterAttempt();
  }

  async function remove() {
    if (!editing) return;
    busy = true;
    error = await app.deleteSmartAlbum(editing);
    afterAttempt();
  }

  /** Closes on success; otherwise continues from the current revision, keeping the user's draft. */
  function afterAttempt() {
    busy = false;
    if (!error) {
      dialog.close();
    } else if (editing) {
      const current = app.smartAlbum(editing.id);
      if (current) editing = current;
      else dialog.close();
    }
  }
</script>

<Dialog bind:this={dialog} {title} wide onclose={() => (open = false)}>
  {#if confirmDelete && editing}
    <div class="form">
      <p>{app.t('smart.deleteConfirm', { name: editing.name })}</p>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button danger" type="button" disabled={busy} onclick={() => void remove()}
          >{app.t('album.reallyDelete')}</button
        >
        <button class="button quiet" type="button" onclick={() => (confirmDelete = false)}>{app.t('common.cancel')}</button>
      </div>
    </div>
  {:else}
    <form onsubmit={submit} class="form">
      <label class="field">
        <span>{app.t('album.name')}</span>
        <!-- svelte-ignore a11y_autofocus -->
        <input type="text" bind:value={name} maxlength="200" required autofocus />
      </label>
      <p class="hint">{app.t('smart.intro')}</p>

      <div class="criteria">
        <label class="field">
          <span>{app.t('smart.kind')}</span>
          <select bind:value={draft.kind}>
            <option value="">{app.t('smart.any')}</option>
            <option value="photos">{app.t('view.kindPhotos')}</option>
            <option value="videos">{app.t('view.kindVideos')}</option>
          </select>
        </label>
        <label class="field">
          <span>{app.t('view.rating')}</span>
          <select bind:value={draft.minRating}>
            <option value={0}>{app.t('smart.any')}</option>
            {#each [1, 2, 3, 4, 5] as n (n)}
              <option value={n}>{app.tp('view.ratingMin', n)}</option>
            {/each}
          </select>
        </label>
        <label class="field">
          <span>{app.t('flag.label')}</span>
          <select bind:value={draft.flag}>
            <option value="">{app.t('smart.any')}</option>
            <option value="pick">{app.t('smart.flag.pick')}</option>
            <option value="reject">{app.t('smart.flag.reject')}</option>
            <option value="none">{app.t('smart.flag.none')}</option>
          </select>
        </label>
        <label class="field">
          <span>{app.t('smart.location')}</span>
          <select bind:value={draft.location}>
            <option value="">{app.t('smart.any')}</option>
            <option value="known">{app.t('smart.location.known')}</option>
            <option value="unknown">{app.t('smart.location.unknown')}</option>
          </select>
        </label>
        <label class="field">
          <span>{app.t('smart.availability')}</span>
          <select bind:value={draft.availability}>
            <option value="">{app.t('smart.any')}</option>
            <option value="online">{app.t('smart.availability.online')}</option>
            <option value="offline">{app.t('smart.availability.offline')}</option>
          </select>
        </label>
        <label class="field">
          <span>{app.t('smart.edited')}</span>
          <select bind:value={draft.edited}>
            <option value="">{app.t('smart.any')}</option>
            <option value="yes">{app.t('smart.edited.yes')}</option>
            <option value="no">{app.t('smart.edited.no')}</option>
          </select>
        </label>
        <label class="check favorite">
          <input type="checkbox" bind:checked={draft.favorite} />
          <span>{app.t('smart.favorite')}</span>
        </label>
      </div>

      <fieldset>
        <legend>{app.t('smart.period')}</legend>
        <div class="period">
          <label class="field">
            <span>{app.t('smart.from')}</span>
            <input type="date" bind:value={draft.from} aria-invalid={badPeriod} />
          </label>
          <label class="field">
            <span>{app.t('smart.to')}</span>
            <input type="date" bind:value={draft.to} aria-invalid={badPeriod} />
          </label>
        </div>
      </fieldset>

      <div class="lists">
        <fieldset>
          <legend>{app.t('smart.formats')}</legend>
          {#if formats.length === 0}
            <p class="hint">{app.t('smart.noValues')}</p>
          {:else}
            <div class="choices">
              {#each formats as format (format)}
                <label class="check">
                  <input type="checkbox" value={format} bind:group={draft.formats} />
                  <span>{formatLabel(format as MediaFormat)}</span>
                  <span class="count">{counts.format.get(format) ?? 0}</span>
                </label>
              {/each}
            </div>
          {/if}
        </fieldset>
        <fieldset>
          <legend>{app.t('smart.roots')}</legend>
          <div class="choices">
            {#each app.folders as folder (folder.id)}
              <label class="check">
                <input type="checkbox" value={folder.id} bind:group={draft.roots} />
                <span>{folder.display_name}</span>
              </label>
            {/each}
          </div>
        </fieldset>
        <fieldset>
          <legend>{app.t('smart.importSources')}</legend>
          {#if importSources.length === 0}
            <p class="hint">{app.t('smart.noImports')}</p>
          {:else}
            <div class="choices scroll">
              {#each importSources as source (source)}
                <label class="check" title={source}>
                  <input type="checkbox" value={source} bind:group={draft.importSources} />
                  <span>{sourceLabel(source)}</span>
                  <span class="count">{counts.source.get(source) ?? 0}</span>
                </label>
              {/each}
            </div>
          {/if}
        </fieldset>
        <fieldset>
          <legend>{app.t('smart.cameras')}</legend>
          {#if cameras.length === 0}
            <p class="hint">{app.t('smart.noValues')}</p>
          {:else}
            <div class="choices scroll">
              {#each cameras as camera (camera)}
                <label class="check">
                  <input type="checkbox" value={camera} bind:group={draft.cameras} />
                  <span>{camera}{#if counts.make.get(camera)}<span class="muted make">{counts.make.get(camera)}</span>{/if}</span>
                  <span class="count">{counts.camera.get(camera) ?? 0}</span>
                </label>
              {/each}
            </div>
          {/if}
        </fieldset>
        <fieldset>
          <legend>{app.t('smart.lenses')}</legend>
          {#if lenses.length === 0}
            <p class="hint">{app.t('smart.noValues')}</p>
          {:else}
            <div class="choices scroll">
              {#each lenses as lens (lens)}
                <label class="check">
                  <input type="checkbox" value={lens} bind:group={draft.lenses} />
                  <span>{lens}</span>
                  <span class="count">{counts.lens.get(lens) ?? 0}</span>
                </label>
              {/each}
            </div>
          {/if}
        </fieldset>
      </div>

      <fieldset>
        <legend>{app.t('smart.tags')}</legend>
        <div class="tags">
          {#each draft.tags as tag, i (tag)}
            <span class="chip">
              <Icon name="tag" size={13} />{tag}
              <button
                type="button"
                class="chip-remove"
                aria-label={app.t('smart.removeTag', { tag })}
                title={app.t('smart.removeTag', { tag })}
                onclick={() => draft.tags.splice(i, 1)}><Icon name="close" size={12} /></button
              >
            </span>
          {/each}
          {#if tagChoices.length > 0}
            <select bind:value={tagChoice} onchange={addTag} aria-label={app.t('smart.addTag')}>
              <option value="">{app.t('smart.addTag')}</option>
              {#each tagChoices as path (path)}
                <option value={path}>{path}</option>
              {/each}
            </select>
          {:else if draft.tags.length === 0}
            <p class="hint">{app.t('sidebar.noTags')}</p>
          {/if}
        </div>
      </fieldset>

      <p class="preview" role="status" aria-live="polite">
        {#if empty}
          {app.t('smart.needsCriterion')}
        {:else if badPeriod}
          <span class="error-text">{app.t('smart.invalidPeriod')}</span>
        {:else if preview !== null}
          {app.tp('smart.preview', preview)}
        {/if}
      </p>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !name.trim() || empty || badPeriod}>
          {editing ? app.t('album.save') : app.t('album.create')}
        </button>
        <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
        {#if editing}
          <span class="spacer"></span>
          <button
            class="button quiet danger-text"
            type="button"
            onclick={() => {
              error = null;
              confirmDelete = true;
            }}>{app.t('album.delete')}</button
          >
        {/if}
      </div>
    </form>
  {/if}
</Dialog>

<style>
  .form {
    display: grid;
    gap: var(--space-4);
  }
  .form p {
    margin: 0;
  }
  .field {
    display: grid;
    gap: var(--space-1);
    min-width: 0;
  }
  .field > span,
  legend {
    color: var(--muted);
    font-size: 12.5px;
  }
  legend {
    padding: 0;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
    display: grid;
    gap: var(--space-2);
    align-content: start;
  }
  .criteria {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
    gap: var(--space-3);
    align-items: end;
  }
  .period {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 200px));
    gap: var(--space-3);
  }
  .lists {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: var(--space-4);
  }
  .choices {
    display: grid;
    gap: 2px;
  }
  .choices.scroll {
    max-height: 168px;
    overflow: auto;
    padding-right: var(--space-1);
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 26px;
    cursor: pointer;
  }
  .check > span:first-of-type {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .make {
    margin-left: var(--space-2);
  }
  .favorite {
    min-height: 32px;
  }
  .count,
  .muted {
    color: var(--muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px 2px 8px;
    border: 1px solid var(--border);
    border-radius: 999px;
    font-size: 12.5px;
  }
  .chip-remove {
    display: inline-grid;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .chip-remove:hover {
    background: var(--hover, rgba(127, 127, 127, 0.15));
    color: var(--text);
  }
  input[type='text'],
  input[type='date'],
  select {
    min-height: 32px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    min-width: 0;
  }
  input[aria-invalid='true'] {
    border-color: var(--danger);
  }
  .preview {
    min-height: 1.4em;
    color: var(--muted);
  }
  .actions {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .spacer {
    flex: 1;
  }
  .danger {
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
  }
  .danger-text {
    color: var(--danger);
  }
  .hint {
    color: var(--muted);
    font-size: 12px;
  }
</style>
