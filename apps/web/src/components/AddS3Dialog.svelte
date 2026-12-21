<script lang="ts">
  import { app } from '../lib/state.svelte';
  import Dialog from './Dialog.svelte';

  let dialog: Dialog;
  let endpoint = $state('');
  let region = $state('');
  let bucket = $state('');
  let prefix = $state('');
  let accessKey = $state('');
  let secretKey = $state('');
  let pathStyle = $state(true);
  let managed = $state(false);
  let name = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  export function open() {
    endpoint = '';
    region = '';
    bucket = '';
    prefix = '';
    accessKey = '';
    secretKey = '';
    pathStyle = true;
    managed = false;
    name = '';
    error = null;
    dialog.open();
  }

  const provided = $derived(app.system?.provided_storage === true);

  async function useProvided() {
    busy = true;
    error = await app.addProvidedStorage(name.trim() || null);
    busy = false;
    if (!error) dialog.close();
  }

  const ready = $derived(bucket.trim() !== '' && accessKey.trim() !== '' && secretKey !== '');

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    const custom = endpoint.trim() !== '';
    error = await app.addS3Root({
      display_name: name.trim() || null,
      endpoint: custom ? endpoint.trim() : null,
      region: region.trim(),
      bucket: bucket.trim(),
      prefix: prefix.trim(),
      path_style: custom ? pathStyle : false,
      access_key_id: accessKey.trim(),
      secret_access_key: secretKey,
      managed,
    });
    busy = false;
    // The secret is not kept in the page once it was sent.
    secretKey = '';
    if (!error) dialog.close();
  }
</script>

<Dialog bind:this={dialog} title={app.t('s3.addTitle')}>
  <form onsubmit={submit} class="form" autocomplete="off">
    {#if provided}
      <p class="hint">{app.t('s3.providedIntro')}</p>
      <div class="actions">
        <button class="button primary" type="button" onclick={useProvided} disabled={busy}>
          {app.t('s3.useProvided')}
        </button>
      </div>
      <p class="hint">{app.t('s3.orOwn')}</p>
    {/if}
    <p class="hint">{app.t('s3.intro')}</p>
    <div class="field">
      <label for="s3-endpoint">{app.t('s3.endpoint')}</label>
      <input
        id="s3-endpoint"
        type="url"
        bind:value={endpoint}
        placeholder="https://s3.example.ch"
        spellcheck="false"
        aria-describedby="s3-endpoint-hint"
      />
      <small id="s3-endpoint-hint">{app.t('s3.endpointHint')}</small>
    </div>
    <div class="pair">
      <label>
        <span>{app.t('s3.bucket')}</span>
        <input id="s3-bucket" bind:value={bucket} required spellcheck="false" />
      </label>
      <label>
        <span>{app.t('s3.prefix')}</span>
        <input id="s3-prefix" bind:value={prefix} placeholder="photos/family" spellcheck="false" />
      </label>
    </div>
    <div class="pair">
      <label>
        <span>{app.t('s3.region')}</span>
        <input id="s3-region" bind:value={region} placeholder="us-east-1" spellcheck="false" />
      </label>
      <label>
        <span>{app.t('s3.name')}</span>
        <input id="s3-name" bind:value={name} />
      </label>
    </div>
    <label>
      <span>{app.t('s3.accessKey')}</span>
      <input id="s3-access-key" bind:value={accessKey} required spellcheck="false" autocomplete="off" />
    </label>
    <div class="field">
      <label for="s3-secret-key">{app.t('s3.secretKey')}</label>
      <input
        id="s3-secret-key"
        type="password"
        bind:value={secretKey}
        required
        autocomplete="new-password"
        aria-describedby="s3-secret-hint"
      />
      <small id="s3-secret-hint">{app.t('s3.secretHint')}</small>
    </div>
    {#if endpoint.trim() !== ''}
      <label class="check">
        <input id="s3-path-style" type="checkbox" bind:checked={pathStyle} />
        <span>{app.t('s3.pathStyle')}</span>
      </label>
    {/if}
    <div class="field">
      <label class="check">
        <input id="s3-managed" type="checkbox" bind:checked={managed} aria-describedby="s3-managed-hint" />
        <span>{app.t('s3.managed')}</span>
      </label>
      <small id="s3-managed-hint">{app.t(managed ? 's3.managedHint' : 's3.referencedHint')}</small>
    </div>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    <div class="actions">
      <button class="button primary" type="submit" disabled={busy || !ready}>{app.t('s3.submit')}</button>
      <button class="button quiet" type="button" onclick={() => dialog.close()}>{app.t('common.cancel')}</button>
    </div>
  </form>
</Dialog>

<style>
  .form {
    display: grid;
    gap: var(--space-3);
    max-width: 34rem;
  }
  label,
  .field {
    display: grid;
    gap: var(--space-1);
  }
  label.check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
  }
  small,
  .hint {
    color: var(--muted);
  }
  .hint {
    margin: 0;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
</style>
