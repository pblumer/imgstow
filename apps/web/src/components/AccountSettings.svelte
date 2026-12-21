<script lang="ts">
  // The own account on a server (ADR 0054): password and sessions.
  import { ApiError } from '../lib/api';
  import type { SessionInfo } from '../lib/api-types';
  import { passwordProblem } from '../lib/accounts';
  import { app } from '../lib/state.svelte';

  let current = $state('');
  let next = $state('');
  let repeat = $state('');
  let message = $state<string | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let sessions = $state<SessionInfo[] | null>(null);
  let sessionError = $state<string | null>(null);

  async function changePassword(event: SubmitEvent) {
    event.preventDefault();
    message = null;
    const problem = passwordProblem(next, repeat);
    if (problem) {
      error = app.t(problem);
      return;
    }
    busy = true;
    try {
      await app.api.changePassword(current, next);
      current = next = repeat = '';
      error = null;
      message = app.t('account.passwordChanged');
      void loadSessions();
    } catch (err) {
      if (err instanceof ApiError && err.status === 403) error = app.t('account.wrongPassword');
      else if (err instanceof ApiError && err.status === 429) error = app.t('signin.tooManyAccount');
      else error = app.describeError(err);
    } finally {
      busy = false;
    }
  }

  async function loadSessions() {
    try {
      sessions = await app.api.accountSessions();
      sessionError = null;
    } catch (err) {
      sessionError = app.describeError(err);
    }
  }

  async function end(id: string) {
    try {
      await app.api.revokeSession(id);
    } catch (err) {
      sessionError = app.describeError(err);
    }
    await loadSessions();
  }

  function when(time: string): string {
    return new Date(time).toLocaleString(app.locale, { dateStyle: 'medium', timeStyle: 'short' });
  }
</script>

{#if app.user}
  <details
    class="section"
    ontoggle={(e) => {
      if (e.currentTarget.open) void loadSessions();
    }}
  >
    <summary>{app.t('account.title')}</summary>
    <p class="muted">
      {app.t('account.signedInAs', { name: app.user.display_name, username: app.user.username })}
      {#if app.user.is_admin}· {app.t('account.admin')}{/if}
    </p>
    <form class="grid" onsubmit={changePassword} aria-labelledby="account-password-title">
      <h3 id="account-password-title">{app.t('account.changePassword')}</h3>
      <input type="text" class="hidden" autocomplete="username" value={app.user.username} readonly tabindex="-1" aria-hidden="true" />
      <div class="field">
        <label for="account-current">{app.t('account.currentPassword')}</label>
        <input id="account-current" class="input" type="password" bind:value={current} autocomplete="current-password" />
      </div>
      <div class="field">
        <label for="account-new">{app.t('account.newPassword')}</label>
        <input
          id="account-new"
          class="input"
          type="password"
          bind:value={next}
          autocomplete="new-password"
          aria-describedby="account-rule"
        />
        <p class="hint" id="account-rule">{app.t('account.passwordRule')}</p>
      </div>
      <div class="field">
        <label for="account-repeat">{app.t('account.repeatPassword')}</label>
        <input id="account-repeat" class="input" type="password" bind:value={repeat} autocomplete="new-password" />
      </div>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      {#if message}<p role="status">{message}</p>{/if}
      <div>
        <button class="button" type="submit" disabled={busy || !current || !next || !repeat}>
          {app.t('account.changePassword')}
        </button>
      </div>
    </form>
    <h3>{app.t('account.sessions')}</h3>
    {#if sessionError}<p class="error-text" role="alert">{sessionError}</p>{/if}
    {#if sessions}
      <ul class="list">
        {#each sessions as session (session.id)}
          <li>
            <span>
              <strong>{session.client || '—'}</strong>
              <span class="muted">{app.t('account.lastSeen', { time: when(session.last_seen_at) })}</span>
            </span>
            {#if session.current}
              <span class="muted">{app.t('account.thisSession')}</span>
            {:else}
              <button class="button" type="button" onclick={() => void end(session.id)}>{app.t('account.endSession')}</button>
            {/if}
          </li>
        {/each}
      </ul>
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
  .grid {
    display: grid;
    gap: var(--space-3);
  }
  .muted,
  .hint {
    color: var(--muted);
    font-size: 13px;
    margin: var(--space-2) 0;
  }
  .hidden {
    display: none;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-2);
  }
  .list li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-3);
  }
  .list li > span {
    display: grid;
  }
</style>
