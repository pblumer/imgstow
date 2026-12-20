<script lang="ts">
  // Non-destructive video editor (VID-01.2): trim the start and end, turn,
  // flip and mute. The player shows the result live (the clip only, turned
  // and flipped); every committed change is a saved revision with undo and
  // redo across restarts (CAT-06). The original is never touched; an export
  // writes a new file.
  import { tick } from 'svelte';
  import { ApiError } from '../lib/api';
  import type { EditVariant } from '../lib/api-types';
  import {
    clipRange,
    flip,
    formatClipTime,
    neutralVideoRecipe,
    normalizeVideo,
    rotate,
    sameRecipe,
    withTrim,
    type VideoRecipe,
  } from '../lib/recipe';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';
  import VideoPane from './VideoPane.svelte';

  type Props = { onexport?: (variant: string | null) => void };
  let { onexport }: Props = $props();

  const asset = $derived(app.editor?.kind === 'video' ? app.editor : null);

  let root = $state<HTMLElement>();
  let player = $state<HTMLVideoElement | null>(null);
  let variant = $state.raw<EditVariant | null>(null);
  let draft = $state.raw<VideoRecipe>(neutralVideoRecipe());
  let before = $state(false);
  let position = $state(0);
  let returnFocus: HTMLElement | null = null;
  /** Saves run one after another, each with the token of the previous answer. */
  let saving: Promise<void> = Promise.resolve();

  const durationMs = $derived(asset?.duration_ms ?? Math.round((player?.duration || 0) * 1000));
  const clip = $derived(clipRange(draft, durationMs));
  const canUndo = $derived(!!variant && variant.head > 0 && (variant.head > variant.oldest || variant.oldest === 1));
  const canRedo = $derived(!!variant && variant.head < variant.latest);
  const edited = $derived(!sameRecipe(draft, neutralVideoRecipe()));

  $effect(() => {
    const current = asset;
    if (!current) return;
    returnFocus ??= document.activeElement as HTMLElement | null;
    root?.focus({ preventScroll: true });
    void load(current.id);
  });

  // The player's position, for setting trim edges where it stands.
  $effect(() => {
    const video = player;
    if (!video) return;
    const update = () => (position = video.currentTime);
    video.addEventListener('timeupdate', update);
    video.addEventListener('seeked', update);
    return () => {
      video.removeEventListener('timeupdate', update);
      video.removeEventListener('seeked', update);
    };
  });

  async function load(id: string) {
    try {
      const variants = await app.api.editVariants(id);
      variant = variants[0] ?? null;
    } catch (err) {
      app.showNotice(app.describeError(err));
      variant = null;
    }
    draft = normalizeVideo(variant?.recipe);
  }

  /** Shows and saves a change as a new revision. */
  function commit(next: VideoRecipe) {
    draft = next;
    const id = asset?.id;
    if (!id) return;
    saving = saving.then(async () => {
      const base = variant;
      if (base && sameRecipe(next, normalizeVideo(base.recipe))) return;
      if (!base && sameRecipe(next, neutralVideoRecipe())) return;
      try {
        variant = base
          ? await app.api.saveEdit(base.id, base.revision, next)
          : await app.api.createEditVariant(id, app.t('editor.defaultName'), next);
      } catch (err) {
        await failed(err, id);
      }
      keepFocus();
    });
  }

  function step(kind: 'undo' | 'redo') {
    const id = asset?.id;
    if (!id) return;
    saving = saving.then(async () => {
      const base = variant;
      if (!base) return;
      try {
        variant = await app.api.stepEdit(base.id, base.revision, kind);
        draft = normalizeVideo(variant.recipe);
      } catch (err) {
        await failed(err, id);
      }
      keepFocus();
    });
  }

  async function failed(err: unknown, id: string) {
    if (err instanceof ApiError && err.status === 409) {
      app.showNotice(app.t('editor.conflict'));
      await load(id);
    } else {
      app.showNotice(app.describeError(err));
    }
  }

  function keepFocus() {
    void tick().then(() => {
      const active = document.activeElement as HTMLButtonElement | null;
      if (root && (!root.contains(active) || active?.disabled)) root.focus({ preventScroll: true });
    });
  }

  /** Sets the start or end to where the player stands. */
  function trimHere(edge: 'start' | 'end') {
    if (!player) return;
    commit(withTrim(draft, edge, player.currentTime * 1000, durationMs));
  }

  function playClip() {
    if (!player) return;
    player.currentTime = clip.start;
    void player.play();
  }

  /** Moves the player to a trim edge while it is dragged, so the frame shows. */
  function seek(ms: number) {
    if (player) player.currentTime = ms / 1000;
  }

  function close() {
    player?.pause();
    app.closeEditor();
    const target = returnFocus;
    returnFocus = null;
    target?.focus({ preventScroll: true });
  }

  function onKeydown(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    const typing = target.tagName === 'INPUT' && (target as HTMLInputElement).type !== 'range';
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z' && !typing) {
      event.preventDefault();
      step(event.shiftKey ? 'redo' : 'undo');
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'y' && !typing) {
      event.preventDefault();
      step('redo');
    } else if (!typing && !event.ctrlKey && !event.metaKey && (event.key === 'i' || event.key === 'o')) {
      event.preventDefault();
      trimHere(event.key === 'i' ? 'start' : 'end');
    }
  }
</script>

{#if asset}
  <div
    class="editor"
    bind:this={root}
    role="dialog"
    aria-modal="true"
    aria-label={app.t('editor.title', { name: asset.file_name })}
    tabindex="-1"
    onkeydown={onKeydown}
  >
    <header class="bar">
      <strong class="name">{asset.file_name}</strong>
      <div class="tools">
        <button class="icon-button" type="button" aria-label={app.t('editor.undo')} disabled={!canUndo} onclick={() => step('undo')}>
          <Icon name="undo" />
        </button>
        <button class="icon-button" type="button" aria-label={app.t('editor.redo')} disabled={!canRedo} onclick={() => step('redo')}>
          <Icon name="redo" />
        </button>
        <button class="button" type="button" aria-pressed={before} onclick={() => (before = !before)}>
          {app.t('editor.before')}
        </button>
        <button class="button" type="button" disabled={!edited} onclick={() => commit(neutralVideoRecipe())}>
          {app.t('editor.resetAll')}
        </button>
        {#if onexport}
          <button class="button primary" type="button" onclick={() => onexport(variant?.id ?? null)}>
            {app.t('editor.export')}
          </button>
        {/if}
        <button class="icon-button" type="button" aria-label={app.t('editor.close')} onclick={close}>
          <Icon name="close" />
        </button>
      </div>
    </header>

    <div class="body">
      <div class="stage">
        <VideoPane
          {asset}
          label={app.t('editor.result', { name: asset.file_name })}
          recipe={before ? null : draft}
          bind:element={player}
        />
      </div>

      <aside class="panel" aria-label={app.t('videoEditor.controls')}>
        <section>
          <h3>{app.t('videoEditor.trim')}</h3>
          <p class="clip" aria-live="polite">
            {app.t('videoEditor.clip', {
              start: formatClipTime(clip.start * 1000),
              end: formatClipTime(clip.end * 1000),
              length: formatClipTime((clip.end - clip.start) * 1000),
            })}
          </p>
          {#if durationMs > 0}
            <label class="slider">
              <span>{app.t('videoEditor.start')} <span class="time">{formatClipTime(draft.video.trim_start_ms)}</span></span>
              <input
                aria-valuetext={formatClipTime(draft.video.trim_start_ms)}
                type="range"
                min="0"
                max={durationMs}
                step="100"
                value={draft.video.trim_start_ms}
                oninput={(e) => {
                  draft = withTrim(draft, 'start', Number(e.currentTarget.value), durationMs);
                  seek(draft.video.trim_start_ms);
                }}
                onchange={() => commit(draft)}
              />
            </label>
            <label class="slider">
              <span>{app.t('videoEditor.end')} <span class="time">{formatClipTime(draft.video.trim_end_ms ?? durationMs)}</span></span>
              <input
                aria-valuetext={formatClipTime(draft.video.trim_end_ms ?? durationMs)}
                type="range"
                min="0"
                max={durationMs}
                step="100"
                value={draft.video.trim_end_ms ?? durationMs}
                oninput={(e) => {
                  draft = withTrim(draft, 'end', Number(e.currentTarget.value), durationMs);
                  seek(draft.video.trim_end_ms ?? durationMs);
                }}
                onchange={() => commit(draft)}
              />
            </label>
          {/if}
          <div class="row">
            <button class="button" type="button" disabled={!player} onclick={() => trimHere('start')} title="I">
              {app.t('videoEditor.startHere')}
            </button>
            <button class="button" type="button" disabled={!player} onclick={() => trimHere('end')} title="O">
              {app.t('videoEditor.endHere')}
            </button>
            <button class="button" type="button" disabled={!player} onclick={playClip}>
              <Icon name="play" size={16} />
              {app.t('videoEditor.playClip')}
            </button>
          </div>
          <p class="hint">{app.t('videoEditor.position', { at: formatClipTime(position * 1000) })}</p>
        </section>

        <section>
          <h3>{app.t('editor.geometry')}</h3>
          <div class="row">
            <button class="icon-button" type="button" aria-label={app.t('editor.rotateLeft')} onclick={() => commit(rotate(draft, false) as VideoRecipe)}>
              <Icon name="rotate-left" />
            </button>
            <button class="icon-button" type="button" aria-label={app.t('editor.rotateRight')} onclick={() => commit(rotate(draft, true) as VideoRecipe)}>
              <Icon name="rotate-right" />
            </button>
            <button class="icon-button" type="button" aria-label={app.t('editor.flipH')} onclick={() => commit(flip(draft, true) as VideoRecipe)}>
              <Icon name="flip-h" />
            </button>
            <button class="icon-button" type="button" aria-label={app.t('editor.flipV')} onclick={() => commit(flip(draft, false) as VideoRecipe)}>
              <Icon name="flip-v" />
            </button>
          </div>
        </section>

        <section>
          <h3>{app.t('videoEditor.sound')}</h3>
          <label class="check">
            <input
              type="checkbox"
              checked={draft.video.mute}
              onchange={(e) => commit({ ...draft, video: { ...draft.video, mute: e.currentTarget.checked } })}
            />
            {app.t('videoEditor.mute')}
          </label>
        </section>
      </aside>
    </div>
  </div>
{/if}

<style>
  .editor {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    grid-template-rows: auto 1fr;
    background: var(--surface);
    color: var(--text);
    outline: none;
  }
  .bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tools,
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    flex-wrap: wrap;
  }
  .body {
    display: grid;
    grid-template-columns: 1fr 320px;
    min-height: 0;
  }
  .stage {
    position: relative;
    display: grid;
    place-items: center;
    background: #111;
    min-height: 0;
    overflow: hidden;
  }
  .panel {
    overflow-y: auto;
    border-left: 1px solid var(--border);
    padding: var(--space-3);
    display: grid;
    align-content: start;
    gap: var(--space-4);
  }
  h3 {
    margin: 0 0 var(--space-2);
    font-size: 13px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-muted);
  }
  .slider {
    display: grid;
    gap: 2px;
    margin-bottom: var(--space-2);
    font-size: 13px;
  }
  .slider > span {
    display: flex;
    justify-content: space-between;
  }
  .time,
  .clip {
    font-variant-numeric: tabular-nums;
  }
  .clip,
  .hint {
    margin: 0 0 var(--space-2);
    font-size: 13px;
  }
  .hint {
    color: var(--text-muted);
  }
  .check {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    font-size: 13px;
  }
</style>
