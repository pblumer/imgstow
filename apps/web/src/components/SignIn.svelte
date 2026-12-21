<script lang="ts">
  import { app } from '../lib/state.svelte';
  import Logo from './Logo.svelte';

  const accounts = $derived(app.signInMethod === 'accounts');
  let key = $state('');
  let username = $state('');
  let password = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);
  const ready = $derived(accounts ? username.trim() !== '' && password !== '' : key.trim() !== '');

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!ready) return;
    busy = true;
    error = accounts ? await app.signInAccount(username, password) : await app.signIn(key);
    if (error) password = '';
    busy = false;
  }
</script>

<main class="center">
  <form class="card" onsubmit={submit} aria-labelledby="signin-title">
    <div class="brand"><Logo size={30} /> <span>imgstow</span></div>
    <h1 id="signin-title">{app.t('signin.title')}</h1>
    <p class="lead">{app.t(accounts ? 'signin.leadAccount' : 'signin.lead')}</p>
    {#if accounts}
      <div class="field">
        <label for="signin-username">{app.t('signin.username')}</label>
        <input
          id="signin-username"
          class="input"
          bind:value={username}
          autocomplete="username"
          autocapitalize="none"
          spellcheck="false"
          aria-invalid={error ? 'true' : undefined}
        />
      </div>
      <div class="field">
        <label for="signin-password">{app.t('signin.password')}</label>
        <input
          id="signin-password"
          class="input"
          type="password"
          bind:value={password}
          autocomplete="current-password"
          aria-invalid={error ? 'true' : undefined}
          aria-describedby={error ? 'signin-error' : undefined}
        />
      </div>
    {:else}
      <div class="field">
        <label for="access-key">{app.t('signin.key')}</label>
        <input
          id="access-key"
          class="input"
          type="password"
          bind:value={key}
          autocomplete="off"
          spellcheck="false"
          aria-invalid={error ? 'true' : undefined}
          aria-describedby={error ? 'signin-error' : undefined}
        />
      </div>
    {/if}
    {#if error}<p class="error-text" id="signin-error" role="alert">{error}</p>{/if}
    <button class="button primary" type="submit" disabled={busy || !ready}>{app.t('signin.submit')}</button>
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
    width: min(420px, 100%);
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
  .lead {
    margin: 0;
    color: var(--muted);
  }
  button {
    justify-self: start;
  }
</style>
