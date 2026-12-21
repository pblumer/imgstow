<script lang="ts">
  import { passwordProblem } from '../lib/accounts';
  import { app } from '../lib/state.svelte';
  import Logo from './Logo.svelte';

  // A token from the link is used as it is and not shown.
  const fromLink = app.setupToken !== null;
  let token = $state(app.setupToken ?? '');
  let username = $state('');
  let displayName = $state('');
  let password = $state('');
  let repeat = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);
  const ready = $derived(
    token.trim() !== '' && username.trim() !== '' && displayName.trim() !== '' && password !== '' && repeat !== '',
  );

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!ready) return;
    const problem = passwordProblem(password, repeat);
    if (problem) {
      error = app.t(problem);
      return;
    }
    busy = true;
    error = await app.setUpServer(token, username, displayName, password);
    busy = false;
  }
</script>

<main class="center">
  <form class="card" onsubmit={submit} aria-labelledby="setup-title">
    <div class="brand"><Logo size={30} /> <span>imgstow</span></div>
    <h1 id="setup-title">{app.t('setup.title')}</h1>
    <p class="lead">{app.t('setup.lead')}</p>
    {#if !fromLink}
      <div class="field">
        <label for="setup-token">{app.t('setup.token')}</label>
        <input id="setup-token" class="input" type="password" bind:value={token} autocomplete="off" spellcheck="false" />
        <p class="hint">{app.t('setup.tokenHint')}</p>
      </div>
    {/if}
    <div class="field">
      <label for="setup-name">{app.t('setup.displayName')}</label>
      <input id="setup-name" class="input" bind:value={displayName} autocomplete="name" />
    </div>
    <div class="field">
      <label for="setup-username">{app.t('signin.username')}</label>
      <input
        id="setup-username"
        class="input"
        bind:value={username}
        autocomplete="username"
        autocapitalize="none"
        spellcheck="false"
      />
    </div>
    <div class="field">
      <label for="setup-password">{app.t('signin.password')}</label>
      <input
        id="setup-password"
        class="input"
        type="password"
        bind:value={password}
        autocomplete="new-password"
        aria-describedby="setup-rule"
      />
      <p class="hint" id="setup-rule">{app.t('account.passwordRule')}</p>
    </div>
    <div class="field">
      <label for="setup-repeat">{app.t('setup.repeat')}</label>
      <input id="setup-repeat" class="input" type="password" bind:value={repeat} autocomplete="new-password" />
    </div>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    <button class="button primary" type="submit" disabled={busy || !ready}>{app.t('setup.submit')}</button>
  </form>
</main>

<style>
  .center {
    min-height: 100%;
    display: grid;
    place-items: center;
    padding: var(--space-5);
  }
  .card {
    width: min(460px, 100%);
    display: grid;
    gap: var(--space-4);
    padding: var(--space-6);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-weight: 600;
    font-size: 17px;
  }
  .lead,
  .hint {
    margin: 0;
    color: var(--muted);
  }
  .hint {
    font-size: 13px;
  }
  button {
    justify-self: start;
  }
</style>
