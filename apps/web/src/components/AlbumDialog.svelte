<script lang="ts">
  // Create an album or folder, or rename, move and delete one.
  import { moveTargets } from '../lib/albums';
  import type { Album, AlbumKind } from '../lib/api-types';
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';
  import ShareLinks from './ShareLinks.svelte';

  let dialog: Dialog;
  let editing = $state<Album | null>(null);
  let kind = $state<AlbumKind>('album');
  let name = $state('');
  let parent = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);
  let confirmDelete = $state(false);
  /** Counts openings, so the share section starts fresh each time. */
  let openings = $state(0);

  const targets = $derived(moveTargets(app.albums, editing?.id ?? null));
  const hasChildren = $derived(editing ? app.albums.some((a) => a.parent_id === editing!.id) : false);
  const title = $derived(
    editing && confirmDelete
      ? app.t(editing.kind === 'folder' ? 'album.deleteFolderTitle' : 'album.deleteTitle')
      : editing
      ? app.t(editing.kind === 'folder' ? 'album.editFolderTitle' : 'album.editTitle')
      : app.t(kind === 'folder' ? 'album.createFolderTitle' : 'album.createTitle'),
  );

  /** New album or folder, optionally inside a folder. */
  export function create(newKind: AlbumKind, inFolder: string | null = null) {
    editing = null;
    kind = newKind;
    name = '';
    parent = inFolder ?? '';
    reset();
  }

  export function edit(album: Album) {
    editing = album;
    kind = album.kind;
    name = album.name;
    parent = album.parent_id ?? '';
    reset();
  }

  function reset() {
    openings += 1;
    error = null;
    busy = false;
    confirmDelete = false;
    dialog.open();
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    if (editing) {
      const newName = name.trim() !== editing.name ? name : undefined;
      const newParent = parent !== (editing.parent_id ?? '') ? parent || null : undefined;
      error = newName === undefined && newParent === undefined ? null : await app.updateAlbum(editing, newName, newParent);
    } else {
      error = await app.createAlbum(name, kind, parent || null);
    }
    afterAttempt();
  }

  async function remove() {
    if (!editing) return;
    busy = true;
    error = await app.deleteAlbum(editing);
    afterAttempt();
  }

  /** Closes on success; otherwise continues from the current state of the album. */
  function afterAttempt() {
    busy = false;
    if (!error) {
      dialog.close();
    } else if (editing) {
      const current = app.album(editing.id);
      if (current) editing = current;
      else dialog.close();
    }
  }
</script>

<Dialog bind:this={dialog} {title}>
  {#if confirmDelete && editing}
    <div class="form">
      <p>
        {editing.kind === 'folder'
          ? app.t('album.deleteFolderConfirm', { name: editing.name })
          : app.t('album.deleteConfirm', { name: editing.name })}
      </p>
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
      <label class="field">
        <span>{app.t('album.parent')}</span>
        <select bind:value={parent}>
          <option value="">{app.t('album.topLevel')}</option>
          {#each targets as node (node.album.id)}
            <option value={node.album.id}>{'  '.repeat(node.depth)}{node.album.name}</option>
          {/each}
        </select>
      </label>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={busy || !name.trim()}>
          {editing ? app.t('album.save') : app.t('album.create')}
        </button>
        <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
        {#if editing}
          <span class="spacer"></span>
          <button
            class="button quiet danger-text"
            type="button"
            disabled={hasChildren}
            title={hasChildren ? app.t('album.deleteFolderNotEmpty') : undefined}
            onclick={() => {
              error = null;
              confirmDelete = true;
            }}>{app.t('album.delete')}</button
          >
        {/if}
      </div>
      {#if editing && hasChildren}
        <p class="hint">{app.t('album.deleteFolderNotEmpty')}</p>
      {/if}
    </form>
    {#if editing && editing.kind === 'album' && app.user && app.can('share')}
      {#key openings}
        <ShareLinks album={editing} />
      {/key}
    {/if}
  {/if}
</Dialog>

<style>
  .form {
    display: grid;
    gap: var(--space-4);
    min-width: min(420px, calc(100vw - 64px));
  }
  .form p {
    margin: 0;
  }
  .field {
    display: grid;
    gap: var(--space-1);
  }
  .field span {
    color: var(--muted);
    font-size: 12.5px;
  }
  input,
  select {
    min-height: 32px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: var(--surface);
    color: var(--text);
    font: inherit;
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
