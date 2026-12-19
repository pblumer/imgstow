<script lang="ts">
  import type { MetricsReport, Timing } from '../lib/api-types';
  import { formatBytes, formatMs } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import { LOCALES, type Locale } from '../lib/messages';
  import { THUMB_MAX, THUMB_MIN, type Theme } from '../lib/settings';
  import Dialog from './Dialog.svelte';

  let dialog: Dialog;
  export function open() {
    dialog.open();
  }

  const themes: Theme[] = ['system', 'light', 'dark'];
  const localeNames: Record<Locale, string> = { en: 'English', 'de-CH': 'Deutsch (Schweiz)' };

  let metrics = $state<MetricsReport | null | undefined>(undefined);
  const num = $derived(new Intl.NumberFormat(app.locale));

  async function loadMetrics() {
    metrics = await app.loadMetrics();
  }

  function timing(t: Timing): string {
    if (t.median_ms == null || t.p95_ms == null) return app.t('perf.none');
    return app.t('perf.timing', {
      median: formatMs(app.locale, t.median_ms),
      p95: formatMs(app.locale, t.p95_ms),
      count: num.format(t.count),
    });
  }

  function setLocale(value: string) {
    app.updateSettings({ locale: (LOCALES as readonly string[]).includes(value) ? (value as Locale) : null });
  }
</script>

<Dialog bind:this={dialog} title={app.t('top.settings')}>
  <fieldset>
    <legend>{app.t('settings.theme')}</legend>
    {#each themes as theme (theme)}
      <label class="choice">
        <input
          type="radio"
          name="theme"
          value={theme}
          checked={app.settings.theme === theme}
          onchange={() => app.updateSettings({ theme })}
        />
        {app.t(`theme.${theme}`)}
      </label>
    {/each}
  </fieldset>
  <div class="field">
    <label for="settings-language">{app.t('settings.language')}</label>
    <select
      id="settings-language"
      class="input"
      value={app.settings.locale ?? ''}
      onchange={(e) => setLocale(e.currentTarget.value)}
    >
      <option value="">{app.t('settings.languageAuto')}</option>
      {#each LOCALES as locale (locale)}
        <option value={locale}>{localeNames[locale]}</option>
      {/each}
    </select>
  </div>
  <div class="field">
    <label for="settings-thumb">{app.t('settings.thumbSize')}</label>
    <input
      id="settings-thumb"
      type="range"
      min={THUMB_MIN}
      max={THUMB_MAX}
      step="8"
      value={app.settings.thumbSize}
      oninput={(e) => app.updateSettings({ thumbSize: Number(e.currentTarget.value) })}
    />
  </div>
  <div>
    <button class="button" type="button" onclick={() => app.resetSettings()}>{app.t('settings.reset')}</button>
  </div>
  <details
    class="perf"
    ontoggle={(e) => {
      if (e.currentTarget.open) void loadMetrics();
    }}
  >
    <summary>{app.t('perf.title')}</summary>
    <p class="lead">{app.t('perf.lead')}</p>
    {#if metrics === null}
      <p class="error-text" role="alert">{app.t('perf.unavailable')}</p>
    {:else if metrics}
      {@const cache = metrics.cache}
      <dl>
        <dt>{app.t('perf.workers')}</dt>
        <dd>{app.t('perf.workersValue', { scan: metrics.limits.scan_workers, thumbs: metrics.limits.thumbnail_workers })}</dd>
        <dt>{app.t('perf.cache')}</dt>
        <dd>
          {cache.budget_bytes > 0
            ? app.t('perf.cacheValue', {
                size: formatBytes(app.locale, cache.bytes),
                budget: formatBytes(app.locale, cache.budget_bytes),
              })
            : app.t('perf.cacheUnlimited', { size: formatBytes(app.locale, cache.bytes) })}
          {#if cache.evicted_files > 0}<br />{app.t('perf.evicted', { count: num.format(cache.evicted_files) })}{/if}
        </dd>
        <dt>{app.t('perf.hitRatio')}</dt>
        <dd>
          {metrics.thumbnails.hit_ratio == null
            ? app.t('perf.none')
            : new Intl.NumberFormat(app.locale, { style: 'percent', maximumFractionDigits: 1 }).format(
                metrics.thumbnails.hit_ratio,
              )}
        </dd>
        <dt>{app.t('perf.render')}</dt>
        <dd>{timing(metrics.thumbnails.render)}</dd>
        <dt>{app.t('perf.scan')}</dt>
        <dd>{timing(metrics.scan_files)}</dd>
        <dt>{app.t('perf.db')}</dt>
        <dd>{num.format(metrics.db_round_trips)}</dd>
        <dt>{app.t('perf.memory')}</dt>
        <dd>{metrics.memory_peak_bytes == null ? app.t('perf.none') : formatBytes(app.locale, metrics.memory_peak_bytes)}</dd>
      </dl>
      <button class="button quiet small" type="button" onclick={() => void loadMetrics()}>{app.t('perf.refresh')}</button>
    {/if}
  </details>
</Dialog>

<style>
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    gap: var(--space-4);
    flex-wrap: wrap;
  }
  legend {
    font-weight: 600;
    margin-bottom: var(--space-2);
    padding: 0;
  }
  .choice {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
  }
  input[type='range'] {
    accent-color: var(--accent);
  }
  .perf summary {
    font-weight: 600;
    cursor: pointer;
  }
  .perf .lead {
    margin: var(--space-2) 0;
    color: var(--muted);
    font-size: 13px;
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-3);
    margin: 0 0 var(--space-3);
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
</style>
