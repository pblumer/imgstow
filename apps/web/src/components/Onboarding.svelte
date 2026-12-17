<script lang="ts">
  import { app } from '../lib/state.svelte';
  import FolderField from './FolderField.svelte';
  import Logo from './Logo.svelte';

  let name = $state(app.t('onboarding.defaultName'));
  let path = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = await app.setUp(name.trim() || app.t('onboarding.defaultName'), path.trim() || null);
    busy = false;
  }

  async function skip() {
    busy = true;
    error = await app.setUp(name.trim() || app.t('onboarding.defaultName'), null);
    busy = false;
  }
</script>

<main class="center">
  <form class="card" onsubmit={submit} aria-labelledby="onboarding-title">
    <div class="brand"><Logo size={30} /> <span>imgstow</span></div>
    <h1 id="onboarding-title">{app.t('onboarding.title')}</h1>
    <p class="lead">{app.t('onboarding.lead')}</p>
    <div class="field">
      <label for="library-name">{app.t('onboarding.libraryName')}</label>
      <input id="library-name" class="input" bind:value={name} maxlength="120" />
    </div>
    <FolderField id="onboarding-folder" bind:value={path} />
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    <div class="actions">
      <button class="button primary" type="submit" disabled={busy || !path.trim()}>{app.t('onboarding.start')}</button>
      <button class="button quiet" type="button" disabled={busy} onclick={skip}>{app.t('onboarding.skip')}</button>
    </div>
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
    width: min(560px, 100%);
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
  .actions {
    display: flex;
    gap: var(--space-2);
    flex-wrap: wrap;
  }
</style>
