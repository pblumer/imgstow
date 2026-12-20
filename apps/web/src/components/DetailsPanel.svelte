<script lang="ts">
  import { formatBytes, formatCapture, formatCoordinate, formatDuration, formatTimestamp } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import Icon from './Icon.svelte';
  import OrganizePanel from './OrganizePanel.svelte';

  const many = $derived(app.selection.size > 1);
  const detail = $derived(app.selected >= 0 && !many ? app.detail : null);
  const size = $derived(detail?.locations[0]?.size_bytes);
  const hasDescriptive = $derived(
    !!detail &&
      !!(detail.title || detail.description || detail.creator || detail.copyright || detail.keywords.length > 0),
  );
</script>

<aside class="details" aria-label={app.t('details.label')}>
  <h2>{app.t('details.label')}</h2>
  {#if many}
    <p class="selection">
      <strong>{app.tp('select.count', app.selection.size)}</strong>
      <button class="link" type="button" onclick={() => app.clearSelection()}>{app.t('select.clear')}</button>
    </p>
    <OrganizePanel single={null} />
  {:else if !detail}
    <p class="none">{app.t('details.none')}</p>
  {:else}
    <OrganizePanel single={detail} />
    {#if detail.trashed_at}
      <p class="trashed">{app.t('trash.since', { time: formatTimestamp(app.locale, detail.trashed_at) })}</p>
    {/if}
    <dl>
      <dt>{app.t('details.file')}</dt>
      <dd class="file">{detail.file_name}</dd>

      {#if detail.title}
        <dt>{app.t('details.title')}</dt>
        <dd>{detail.title}</dd>
      {/if}
      {#if detail.description}
        <dt>{app.t('details.description')}</dt>
        <dd class="description">{detail.description}</dd>
      {/if}
      {#if detail.keywords.length > 0}
        <dt>{app.t('details.keywords')}</dt>
        <dd>
          <ul class="keywords">
            {#each detail.keywords as keyword (keyword)}
              <li>{keyword}</li>
            {/each}
          </ul>
        </dd>
      {/if}
      {#if detail.creator}
        <dt>{app.t('details.creator')}</dt>
        <dd>{detail.creator}</dd>
      {/if}
      {#if detail.copyright}
        <dt>{app.t('details.copyright')}</dt>
        <dd>{detail.copyright}</dd>
      {/if}
      {#if detail.file_rating != null && detail.file_rating !== 0}
        <dt>{app.t('details.fileRating')}</dt>
        <dd>
          {detail.file_rating < 0 ? app.t('details.fileRejected') : '★'.repeat(detail.file_rating)}
        </dd>
      {/if}
      {#if hasDescriptive}
        <dd class="hint">{app.t('details.fromFileHint')}</dd>
      {/if}

      <dt>{app.t('details.captured')}</dt>
      <dd>
        {formatCapture(app.locale, detail.capture_local)}
        <span class="sub">
          {detail.capture_offset ? `UTC${detail.capture_offset}` : app.t('details.offsetUnknown')} ·
          {app.t('details.timeSource')}
          {app.t(`source.${detail.capture_source}`)}
        </span>
      </dd>

      {#if detail.width && detail.height}
        <dt>{app.t('details.dimensions')}</dt>
        <dd>{detail.width} × {detail.height}</dd>
      {/if}
      {#if detail.duration_ms != null}
        <dt>{app.t('details.duration')}</dt>
        <dd>{formatDuration(detail.duration_ms)}</dd>
      {/if}

      <dt>{app.t('details.format')}</dt>
      <dd>{detail.format.toUpperCase()}</dd>

      {#if size != null}
        <dt>{app.t('details.size')}</dt>
        <dd>{formatBytes(app.locale, size)}</dd>
      {/if}

      {#if detail.camera_make || detail.camera_model}
        <dt>{app.t('details.camera')}</dt>
        <dd>{[detail.camera_make, detail.camera_model].filter(Boolean).join(' ')}</dd>
      {/if}
      {#if detail.lens_model}
        <dt>{app.t('details.lens')}</dt>
        <dd>{detail.lens_model}</dd>
      {/if}
      {#if detail.gps_latitude != null && detail.gps_longitude != null}
        <dt>{app.t('details.gps')}</dt>
        <dd>{formatCoordinate(app.locale, detail.gps_latitude, detail.gps_longitude)}</dd>
      {/if}
      {#if detail.video_codec || detail.audio_codec}
        <dt>{app.t('details.codecs')}</dt>
        <dd>{[detail.video_codec, detail.audio_codec].filter(Boolean).join(' / ')}</dd>
      {/if}
      {#if detail.video}
        <dt>{app.t('details.playback')}</dt>
        <dd>
          {app.t(`details.playback.${detail.video.playback}`)}
          {#if detail.video.missing_decoders.length > 0}
            <span class="warning" role="note">
              {app.t('details.missingDecoders', { codecs: detail.video.missing_decoders.join(', ') })}
            </span>
          {/if}
        </dd>
      {/if}

      <dt>{app.t('details.copies')}</dt>
      <dd>
        <ul class="copies">
          {#each detail.locations as location (location.id)}
            <li>
              <span class="path">
                <Icon name={location.root_availability === 'offline' ? 'offline' : 'folder'} size={14} />
                {location.root_display_name}/{location.relative_path}
              </span>
              <span class="sub">
                {app.t(`presence.${location.presence}`)} · {app.t(`availability.${location.root_availability}`)} ·
                {#if location.access_mode === 'read_only'}
                  <Icon name="lock" size={12} />
                  {app.t('sidebar.readOnly')}
                {:else}
                  {app.t('sidebar.managed')}
                {/if}
              </span>
              {#if location.sidecar_path}
                <span class="sub">{app.t('details.sidecar')} {location.sidecar_path.split('/').pop()}</span>
              {/if}
              <span class="sub" class:problem={location.sidecar_state === 'failed'} title={location.sidecar_error ?? undefined}>
                {app.t(`details.marks.${location.sidecar_state}`)}
              </span>
              <span class="sub hash" title={location.content_sha256}>
                {app.t('details.hash')}
                {location.content_sha256.slice(0, 16)}…
              </span>
            </li>
          {/each}
        </ul>
      </dd>
      <dt>{app.t('offline.details')}</dt>
      <dd>
        {detail.offline.stored
          ? app.t('offline.stored')
          : detail.offline.pinned
            ? app.t('offline.waiting')
            : app.t('offline.no')}
      </dd>
    </dl>
  {/if}
</aside>

<style>
  .warning {
    display: block;
    color: var(--warning);
  }
  .trashed {
    margin: 0 0 var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-small);
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    font-size: 12.5px;
  }
  .details {
    width: var(--details-width);
    flex: none;
    overflow-y: auto;
    padding: var(--space-4);
    border-left: 1px solid var(--border);
    background: var(--surface);
  }
  h2 {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--muted);
    margin-bottom: var(--space-3);
  }
  .selection {
    margin: 0 0 var(--space-3);
    display: flex;
    gap: var(--space-2);
    align-items: baseline;
  }
  .link {
    border: 0;
    background: transparent;
    color: var(--muted);
    font-size: 12px;
    text-decoration: underline;
    cursor: pointer;
  }
  .none {
    color: var(--muted);
    margin: 0;
  }
  dl {
    margin: 0;
    display: grid;
    gap: var(--space-1);
  }
  dt {
    color: var(--muted);
    font-size: 12px;
    margin-top: var(--space-2);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .file {
    font-weight: 600;
  }
  .sub.problem {
    color: var(--danger);
  }
  .sub {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    color: var(--muted);
    font-size: 12px;
  }
  .description {
    white-space: pre-line;
  }
  .keywords {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .keywords li {
    padding: 1px 6px;
    border-radius: var(--radius-small);
    background: var(--surface-2);
    font-size: 12px;
  }
  .hint {
    color: var(--muted);
    font-size: 12px;
  }
  .copies {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--space-2);
  }
  .path {
    display: flex;
    gap: 4px;
    align-items: flex-start;
  }
  .path :global(svg) {
    flex: none;
    margin-top: 3px;
  }
  .hash {
    font-family: var(--mono);
    font-size: 11px;
  }
</style>
