<script lang="ts">
  // Account management for administrators (ADR 0054).
  import type { User } from '../lib/api-types';
  import { MIN_PASSWORD_CHARS } from '../lib/accounts';
  import { app } from '../lib/state.svelte';

  let users = $state<User[] | null>(null);
  let error = $state<string | null>(null);
  let username = $state('');
  let displayName = $state('');
  let password = $state('');
  let admin = $state(false);
  let busy = $state(false);
  /** The account a new password is being typed for. */
  let resetting = $state<string | null>(null);
  let newPassword = $state('');

  async function load() {
    try {
      users = await app.api.users();
      error = null;
    } catch (err) {
      error = app.describeError(err);
    }
  }

  async function run(action: () => Promise<unknown>, notice?: string) {
    busy = true;
    try {
      await action();
      error = null;
      if (notice) app.showNotice(notice);
    } catch (err) {
      error = app.describeError(err);
    } finally {
      busy = false;
    }
    await load();
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    if ([...password].length < MIN_PASSWORD_CHARS) {
      error = app.t('account.tooShort');
      return;
    }
    const name = displayName.trim();
    await run(async () => {
      await app.api.createUser({ username: username.trim(), display_name: name, password, is_admin: admin });
      username = displayName = password = '';
      admin = false;
    }, app.t('users.added', { name }));
  }

  async function setPassword(event: SubmitEvent, user: User) {
    event.preventDefault();
    if ([...newPassword].length < MIN_PASSWORD_CHARS) {
      error = app.t('account.tooShort');
      return;
    }
    await run(async () => {
      await app.api.resetPassword(user.id, newPassword);
      resetting = null;
      newPassword = '';
    }, app.t('users.passwordSet', { name: user.display_name }));
  }
</script>

{#if app.user?.is_admin}
  <details
    class="section"
    ontoggle={(e) => {
      if (e.currentTarget.open) void load();
    }}
  >
    <summary>{app.t('users.title')}</summary>
    <p class="muted">{app.t('users.lead')}</p>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    {#if users}
      <ul class="list" aria-label={app.t('users.title')}>
        {#each users as user (user.id)}
          {@const self = user.id === app.user?.id}
          <li>
            <div class="who">
              <strong>{user.display_name}</strong>
              <span class="muted">
                {user.username}{#if user.is_admin} · {app.t('account.admin')}{/if}{#if user.disabled} · {app.t(
                    'users.disabled',
                  )}{/if}{#if self} · {app.t('users.you')}{/if}
              </span>
            </div>
            {#if !self}
              <div class="actions">
                <button
                  class="button"
                  type="button"
                  disabled={busy}
                  onclick={() => void run(() => app.api.updateUser(user.id, { revision: user.revision, is_admin: !user.is_admin }))}
                >
                  {app.t(user.is_admin ? 'users.removeAdmin' : 'users.makeAdmin')}
                </button>
                <button
                  class="button"
                  type="button"
                  disabled={busy}
                  onclick={() => void run(() => app.api.updateUser(user.id, { revision: user.revision, disabled: !user.disabled }))}
                >
                  {app.t(user.disabled ? 'users.enable' : 'users.disable')}
                </button>
                <button
                  class="button"
                  type="button"
                  disabled={busy}
                  onclick={() => {
                    resetting = resetting === user.id ? null : user.id;
                    newPassword = '';
                  }}
                >
                  {app.t('users.resetPassword')}
                </button>
                <button
                  class="button"
                  type="button"
                  disabled={busy}
                  onclick={() =>
                    void run(() => app.api.revokeUserSessions(user.id), app.t('users.sessionsEnded', { name: user.display_name }))}
                >
                  {app.t('users.endSessions')}
                </button>
              </div>
              {#if resetting === user.id}
                <form class="inline" onsubmit={(e) => void setPassword(e, user)}>
                  <label for="reset-{user.id}">{app.t('account.newPassword')}</label>
                  <input id="reset-{user.id}" class="input" type="password" bind:value={newPassword} autocomplete="new-password" />
                  <button class="button primary" type="submit" disabled={busy || !newPassword}>{app.t('users.resetPassword')}</button>
                </form>
              {/if}
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <form class="grid" onsubmit={add} aria-labelledby="users-add-title">
      <h3 id="users-add-title">{app.t('users.add')}</h3>
      <div class="field">
        <label for="users-name">{app.t('users.name')}</label>
        <input id="users-name" class="input" bind:value={displayName} autocomplete="off" />
      </div>
      <div class="field">
        <label for="users-username">{app.t('signin.username')}</label>
        <input id="users-username" class="input" bind:value={username} autocomplete="off" autocapitalize="none" spellcheck="false" />
      </div>
      <div class="field">
        <label for="users-password">{app.t('signin.password')}</label>
        <input
          id="users-password"
          class="input"
          type="password"
          bind:value={password}
          autocomplete="new-password"
          aria-describedby="users-rule"
        />
        <p class="hint" id="users-rule">{app.t('account.passwordRule')}</p>
      </div>
      <label class="choice"><input type="checkbox" bind:checked={admin} /> {app.t('account.admin')}</label>
      <div>
        <button class="button" type="submit" disabled={busy || !username.trim() || !displayName.trim() || !password}>
          {app.t('users.add')}
        </button>
      </div>
    </form>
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
  .grid {
    display: grid;
    gap: var(--space-3);
  }
  .muted,
  .hint {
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
    display: grid;
    gap: var(--space-2);
  }
  .who {
    display: grid;
  }
  .actions,
  .inline {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }
  .choice {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
