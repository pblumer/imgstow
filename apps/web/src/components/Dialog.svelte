<script lang="ts">
  import type { Snippet } from 'svelte';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let {
    title,
    wide = false,
    onclose,
    children,
  }: { title: string; wide?: boolean; onclose?: () => void; children: Snippet } = $props();
  let dialog: HTMLDialogElement;
  const titleId = `dialog-${Math.random().toString(36).slice(2)}`;

  export function open() {
    dialog.showModal();
  }
  export function close() {
    dialog.close();
  }
</script>

<dialog bind:this={dialog} aria-labelledby={titleId} class:wide {onclose}>
  <header>
    <h2 id={titleId}>{title}</h2>
    <button class="icon-button" type="button" onclick={close} aria-label={app.t('common.close')}>
      <Icon name="close" />
    </button>
  </header>
  <div class="body">
    {@render children()}
  </div>
</dialog>

<style>
  dialog.wide {
    width: min(820px, calc(100vw - 32px));
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-3) var(--space-3) var(--space-3) var(--space-5);
    border-bottom: 1px solid var(--border);
  }
  h2 {
    font-size: 15px;
  }
  .body {
    padding: var(--space-5);
    display: grid;
    gap: var(--space-4);
    max-height: 70vh;
    overflow: auto;
  }
</style>
