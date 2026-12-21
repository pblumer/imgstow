<script lang="ts">
  // The people of the open library and their roles (ADR 0055).
  import type { LibraryMember, LibraryRole } from '../lib/api-types';
  import { ROLES } from '../lib/access';
  import { app } from '../lib/state.svelte';

  let members = $state<LibraryMember[] | null>(null);
  let error = $state<string | null>(null);
  let username = $state('');
  let role = $state<LibraryRole>('viewer');
  let busy = $state(false);
  const manage = $derived(app.can('manage'));

  async function load() {
    const library = app.libraryId;
    if (!library) return;
    try {
      members = await app.api.members(library);
      error = null;
    } catch (err) {
      error = app.describeError(err);
    }
  }

  async function run(action: () => Promise<unknown>, notice?: string): Promise<boolean> {
    busy = true;
    try {
      await action();
      error = null;
      if (notice) app.showNotice(notice);
      return true;
    } catch (err) {
      error = app.describeError(err);
      return false;
    } finally {
      busy = false;
    }
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    const library = app.libraryId;
    const name = username.trim();
    if (!library || !name) return;
    if (await run(() => app.api.setMember(library, { username: name, role }), app.t('members.added', { name }))) {
      username = '';
      role = 'viewer';
    }
    await load();
  }

  async function change(member: LibraryMember, next: LibraryRole) {
    const library = app.libraryId;
    if (!library) return;
    await run(() => app.api.setMember(library, { username: member.username, role: next }));
    await load();
  }

  async function remove(member: LibraryMember) {
    const library = app.libraryId;
    if (!library) return;
    const self = member.user_id === app.user?.id;
    const ok = await run(
      () => app.api.removeMember(library, member.user_id),
      self ? app.t('members.left') : app.t('members.removed', { name: member.display_name }),
    );
    if (ok && self) await app.refreshLibraries();
    else await load();
  }
</script>

{#if app.user && app.library}
  <details
    class="section"
    ontoggle={(e) => {
      if (e.currentTarget.open) void load();
    }}
  >
    <summary>{app.t('members.title')}</summary>
    <p class="muted">{app.t('members.lead')}</p>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    {#if members}
      <ul class="list" aria-label={app.t('members.title')}>
        {#each members as member (member.user_id)}
          {@const self = member.user_id === app.user?.id}
          <li>
            <div class="who">
              <strong>{member.display_name}</strong>
              <span class="muted">{member.username}{#if self} · {app.t('users.you')}{/if}</span>
            </div>
            <div class="actions">
              {#if manage}
                <select
                  class="input"
                  aria-label={app.t('members.role')}
                  value={member.role}
                  disabled={busy}
                  onchange={(e) => void change(member, e.currentTarget.value as LibraryRole)}
                >
                  {#each ROLES as r (r)}
                    <option value={r}>{app.t(`role.${r}`)}</option>
                  {/each}
                </select>
              {:else}
                <span>{app.t(`role.${member.role}`)}</span>
              {/if}
              {#if self}
                <button class="button" type="button" disabled={busy} onclick={() => void remove(member)}>
                  {app.t('members.leave')}
                </button>
              {:else if manage}
                <button class="button" type="button" disabled={busy} onclick={() => void remove(member)}>
                  {app.t('members.remove')}
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
    {#if manage}
      <form class="row" onsubmit={add} aria-labelledby="members-add-title">
        <h3 id="members-add-title">{app.t('members.add')}</h3>
        <div class="field">
          <label for="members-username">{app.t('signin.username')}</label>
          <input
            id="members-username"
            class="input"
            bind:value={username}
            autocomplete="off"
            autocapitalize="none"
            spellcheck="false"
          />
        </div>
        <div class="field">
          <label for="members-role">{app.t('members.role')}</label>
          <select id="members-role" class="input" bind:value={role}>
            {#each ROLES as r (r)}
              <option value={r}>{app.t(`role.${r}`)}</option>
            {/each}
          </select>
        </div>
        <div>
          <button class="button" type="submit" disabled={busy || !username.trim()}>{app.t('members.add')}</button>
        </div>
      </form>
    {/if}
  </details>
{/if}

<style>
  .section summary {
    font-weight: 600;
    cursor: pointer;
  }
  h3 {
    font-size: 14px;
    margin: var(--space-3) 0 var(--space-2);
  }
  .row {
    display: grid;
    gap: var(--space-3);
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
    margin: 0;
  }
  .list {
    list-style: none;
    margin: var(--space-3) 0;
    padding: 0;
    display: grid;
    gap: var(--space-3);
  }
  .list li {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    align-items: center;
    justify-content: space-between;
  }
  .who {
    display: grid;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
