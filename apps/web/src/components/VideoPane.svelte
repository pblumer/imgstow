<script lang="ts">
  // One video in the viewer (VID-01.1, ADR 0042). The original plays when the
  // browser supports its container and codecs; otherwise, or when the browser
  // fails on it, a converted preview is made on the server (progress, cancel,
  // retry) and played. A video that cannot be decoded shows its poster and
  // the reason. An edited video (VID-01.2) plays its clip only, turned,
  // flipped and muted as its recipe says.
  import { previewUrl, videoPreviewUrl, videoUrl } from '../lib/api';
  import type { AssetSummary, VideoPreviewState } from '../lib/api-types';
  import { clipRange, normalizeVideo, videoTransform, type VideoRecipe } from '../lib/recipe';
  import { app } from '../lib/state.svelte';

  type Props = {
    asset: AssetSummary;
    label: string;
    autoplay?: boolean;
    onended?: () => void;
    /** The edit to show; when absent, the medium's own shown edit is loaded. */
    recipe?: VideoRecipe | null;
    /** The playing element, for the editor's controls. */
    element?: HTMLVideoElement | null;
  };
  let {
    asset,
    label,
    autoplay = false,
    onended = () => {},
    recipe = undefined,
    element = $bindable(null),
  }: Props = $props();

  /** The edit shown when none is passed: the most recently changed edited variant. */
  let ownRecipe = $state.raw<VideoRecipe | null>(null);
  $effect(() => {
    const id = asset.id;
    const token = asset.edit;
    ownRecipe = null;
    if (recipe !== undefined || !token) return;
    let alive = true;
    void app.api
      .editVariants(id)
      .then((variants) => {
        const shown = variants
          .filter((v) => v.edited)
          .sort((a, b) => b.updated_at.localeCompare(a.updated_at) || b.id.localeCompare(a.id))[0];
        if (alive) ownRecipe = shown ? normalizeVideo(shown.recipe) : null;
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  });
  const edit = $derived(recipe === undefined ? ownRecipe : recipe);
  let duration = $state(0);
  const clip = $derived(edit && duration ? clipRange(edit, duration * 1000) : null);
  const sideways = $derived(!!edit && edit.geometry.quarter_turns % 2 === 1);
  let boxW = $state(0);
  let boxH = $state(0);
  let videoW = $state(0);
  let videoH = $state(0);
  /** A video turned sideways is shrunk only when it would not fit its box. */
  const fit = $derived.by(() => {
    if (!sideways || !boxW || !boxH || !videoW || !videoH) return 1;
    return Math.min(1, boxW / videoH, boxH / videoW);
  });
  const transform = $derived(edit ? `${videoTransform(edit)}${fit !== 1 ? ` scale(${fit})` : ''}` : 'none');

  /**
   * Stops at the clip's end. `timeupdate` comes only every quarter second or
   * so, too coarse for short clips; every frame is checked while playing.
   */
  function watchClipEnd(video: HTMLVideoElement) {
    const check = () => {
      if (video.paused || !clip) return;
      // A clip ending with the video ends by itself (`ended`).
      if (clip.end < video.duration - 0.05 && video.currentTime >= clip.end) {
        video.pause();
        video.currentTime = clip.end;
        onended();
        return;
      }
      requestAnimationFrame(check);
    };
    requestAnimationFrame(check);
  }

  function keepInClip(video: HTMLVideoElement) {
    if (!clip) return;
    if (video.currentTime < clip.start - 0.01 || video.currentTime >= clip.end - 0.01) video.currentTime = clip.start;
  }

  const POLL_MS = 700;

  type Mode =
    | { kind: 'loading' }
    | { kind: 'original' }
    | { kind: 'converted' }
    | { kind: 'preparing'; state: VideoPreviewState | null }
    | { kind: 'failed'; error: string }
    | { kind: 'stopped' }
    | { kind: 'unavailable'; reason: string };

  let mode = $state<Mode>({ kind: 'loading' });
  // Starts (or retries) the conversion of the current video; set per video.
  let convert: (retry: boolean) => Promise<void> = async () => {};

  // A new video: decide from its playback facts.
  $effect(() => {
    const id = asset.id;
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    mode = { kind: 'loading' };

    function show(state: VideoPreviewState) {
      if (!alive) return;
      if (state.status === 'ready') mode = { kind: 'converted' };
      else if (state.status === 'failed') mode = { kind: 'failed', error: state.error ?? '' };
      else if (state.status === 'missing') mode = { kind: 'stopped' };
      else {
        mode = { kind: 'preparing', state };
        timer = setTimeout(() => void poll(), POLL_MS);
      }
    }
    async function poll() {
      try {
        show(await app.api.videoPreview(id));
      } catch (err) {
        if (alive) mode = { kind: 'failed', error: app.describeError(err) };
      }
    }
    convert = async (retry: boolean) => {
      if (!alive) return;
      clearTimeout(timer);
      mode = { kind: 'preparing', state: null };
      try {
        show(await app.api.startVideoPreview(id, retry));
      } catch (err) {
        if (alive) mode = { kind: 'failed', error: app.describeError(err) };
      }
    };
    (async () => {
      try {
        const detail = await app.api.asset(id);
        if (!alive) return;
        const video = detail.video;
        if (!video || video.playback === 'unavailable') {
          const missing = video?.missing_decoders ?? [];
          mode = {
            kind: 'unavailable',
            reason: missing.length
              ? app.t('viewer.video.noDecoder', { codecs: missing.join(', ') })
              : app.t('viewer.video.unreadable'),
          };
        } else if (video.playback === 'original') mode = { kind: 'original' };
        else await convert(false);
      } catch (err) {
        if (alive) mode = { kind: 'failed', error: app.describeError(err) };
      }
    })();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  });

  async function cancel() {
    try {
      await app.api.cancelVideoPreview(asset.id);
    } catch {
      // The state below is fetched again in any case.
    }
    mode = { kind: 'stopped' };
  }

  function percent(state: VideoPreviewState | null): string | null {
    return state?.progress != null ? `${Math.round(state.progress * 100)} %` : null;
  }
</script>

<div class="box" bind:clientWidth={boxW} bind:clientHeight={boxH}></div>
{#if mode.kind === 'original' || mode.kind === 'converted'}
  {#key mode.kind}
    <video
      bind:this={element}
      bind:clientWidth={videoW}
      bind:clientHeight={videoH}
      src={mode.kind === 'original' ? videoUrl(asset.id) : videoPreviewUrl(asset.id)}
      poster={previewUrl(asset.id)}
      controls
      {autoplay}
      muted={edit?.video.mute ?? false}
      style:transform
      aria-label={label}
      data-playback={mode.kind}
      data-edited={edit ? 'true' : undefined}
      data-clip={clip ? `${clip.start}-${clip.end}` : undefined}
      onloadedmetadata={(e) => {
        duration = e.currentTarget.duration;
        keepInClip(e.currentTarget);
      }}
      onplay={(e) => {
        keepInClip(e.currentTarget);
        watchClipEnd(e.currentTarget);
      }}
      {onended}
      onerror={() => {
        // The browser cannot play the original after all: convert it.
        if (mode.kind === 'original') void convert(false);
        else mode = { kind: 'failed', error: app.t('viewer.video.previewBroken') };
      }}
    ></video>
  {/key}
{:else}
  <img class="poster" src={previewUrl(asset.id)} alt={label} draggable="false" />
  <div class="status" role="status" aria-live="polite">
    {#if mode.kind === 'loading'}
      <span>{app.t('viewer.video.loading')}</span>
    {:else if mode.kind === 'preparing'}
      <span>
        {mode.state?.status === 'queued' ? app.t('viewer.video.queued') : app.t('viewer.video.converting')}
        {#if percent(mode.state)}<strong>{percent(mode.state)}</strong>{/if}
      </span>
      {#if mode.state?.status === 'converting' && mode.state.progress != null}
        <progress max="1" value={mode.state.progress}></progress>
      {/if}
      <button type="button" onclick={cancel}>{app.t('viewer.video.cancel')}</button>
    {:else if mode.kind === 'stopped'}
      <span>{app.t('viewer.video.stopped')}</span>
      <button type="button" onclick={() => void convert(false)}>{app.t('viewer.video.convert')}</button>
    {:else if mode.kind === 'failed'}
      <span>{app.t('viewer.video.failed', { error: mode.error })}</span>
      <button type="button" onclick={() => void convert(true)}>{app.t('viewer.video.retry')}</button>
    {:else if mode.kind === 'unavailable'}
      <span>{mode.reason}</span>
    {/if}
  </div>
{/if}

<style>
  .box {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  video {
    transition: transform 0.15s ease-out;
  }
  video,
  .poster {
    max-width: 100%;
    max-height: 100%;
  }
  .poster {
    object-fit: contain;
    opacity: 0.6;
  }
  .status {
    position: absolute;
    bottom: var(--space-3);
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    max-width: min(90%, 560px);
    background: rgb(0 0 0 / 0.7);
    color: #fff;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-small);
    font-size: 13px;
    text-align: center;
  }
  .status strong {
    margin-left: var(--space-1);
    font-variant-numeric: tabular-nums;
  }
  progress {
    width: 140px;
  }
</style>
