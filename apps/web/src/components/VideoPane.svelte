<script lang="ts">
  // One video in the viewer (VID-01.1, ADR 0042). The original plays when the
  // browser supports its container and codecs; otherwise, or when the browser
  // fails on it, a converted preview is made on the server (progress, cancel,
  // retry) and played. A video that cannot be decoded shows its poster and
  // the reason.
  import { previewUrl, videoPreviewUrl, videoUrl } from '../lib/api';
  import type { AssetSummary, VideoPreviewState } from '../lib/api-types';
  import { app } from '../lib/state.svelte';

  type Props = {
    asset: AssetSummary;
    label: string;
    autoplay: boolean;
    onended: () => void;
  };
  let { asset, label, autoplay, onended }: Props = $props();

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

{#if mode.kind === 'original' || mode.kind === 'converted'}
  {#key mode.kind}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      src={mode.kind === 'original' ? videoUrl(asset.id) : videoPreviewUrl(asset.id)}
      poster={previewUrl(asset.id)}
      controls
      {autoplay}
      aria-label={label}
      data-playback={mode.kind}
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
