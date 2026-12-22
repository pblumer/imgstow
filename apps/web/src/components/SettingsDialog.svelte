<script lang="ts">
  import { isActive } from '../lib/api';
  import type { IntegrityReport, MetricsReport, RootUsage, Timing } from '../lib/api-types';
  import { formatBytes, formatMs } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import { LOCALES, type Locale } from '../lib/messages';
  import { THUMB_MAX, THUMB_MIN, type Theme } from '../lib/settings';
  import Dialog from './Dialog.svelte';
  import AccountSettings from './AccountSettings.svelte';
  import MapTilesSettings from './MapTilesSettings.svelte';
  import MembersSettings from './MembersSettings.svelte';
  import ServersSettings from './ServersSettings.svelte';
  import { isDesktopMain } from '../lib/platform';
  import UsersSettings from './UsersSettings.svelte';
  import BackupSettings from './BackupSettings.svelte';

  /** Where the source of this build is available (AGPL-3.0 section 13). */
  const SOURCE_URL = 'https://github.com/pblumer/imgstow';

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

  let usage = $state<RootUsage[] | null | undefined>(undefined);
  const offlineSync = $derived(app.jobs.find((j) => j.kind === 'offline_sync'));
  const offlineKey = $derived(offlineSync && !isActive(offlineSync) ? `${offlineSync.id}:${offlineSync.status}` : null);

  async function loadOffline() {
    const [, u] = await Promise.all([app.loadOffline(), app.loadStorageUsage()]);
    usage = u;
  }

  // A sync finished: show the new state.
  $effect(() => {
    if (offlineKey && usage !== undefined) void loadOffline();
  });

  let verifyContent = $state(false);
  let report = $state<IntegrityReport | null | undefined>(undefined);
  const check = $derived(app.jobs.find((j) => j.kind === 'integrity'));
  const checkKey = $derived(check && !isActive(check) ? `${check.id}:${check.status}` : null);

  $effect(() => {
    const key = checkKey;
    const job = check;
    report = undefined;
    if (!key || !job) return;
    void app.integrityReport(job.id).then((r) => {
      if (checkKey === key) report = r;
    });
  });

  function when(time: string | null | undefined): string {
    return time ? new Date(time).toLocaleString(app.locale, { dateStyle: 'medium', timeStyle: 'short' }) : '';
  }

  function setLocale(value: string) {
    app.updateSettings({ locale: (LOCALES as readonly string[]).includes(value) ? (value as Locale) : null });
  }
</script>

<Dialog bind:this={dialog} title={app.t('top.settings')}>
  <AccountSettings />
  <UsersSettings />
  <MembersSettings />
  <BackupSettings />
  {#if isDesktopMain()}
    <ServersSettings />
  {/if}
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
  <MapTilesSettings />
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
  <details
    class="perf"
    aria-label={app.t('offline.title')}
    ontoggle={(e) => {
      if (e.currentTarget.open) void loadOffline();
    }}
  >
    <summary>{app.t('offline.title')}</summary>
    <p class="lead">{app.t('offline.lead')}</p>
    {#if app.offline}
      {@const o = app.offline}
      <ul class="offline" role="status">
        <li>{app.t('offline.pinned', { count: num.format(o.pinned_media) })}</li>
        <li>{app.t('offline.storedValue', { count: num.format(o.stored_media), bytes: formatBytes(app.locale, o.stored_bytes) })}</li>
        {#if o.on_this_disk > 0}<li>{app.t('offline.onDisk', { count: num.format(o.on_this_disk) })}</li>{/if}
        {#if o.waiting_media > 0}
          <li>{app.t('offline.waitingValue', { count: num.format(o.waiting_media), bytes: formatBytes(app.locale, o.waiting_bytes) })}</li>
        {/if}
        {#if o.unreachable_media > 0}<li>{app.t('offline.unreachable', { count: num.format(o.unreachable_media) })}</li>{/if}
        {#if o.free_bytes != null}<li>{app.t('offline.free', { bytes: formatBytes(app.locale, o.free_bytes) })}</li>{/if}
      </ul>
      <button
        class="button small"
        type="button"
        disabled={!!offlineSync && isActive(offlineSync)}
        onclick={() => void app.syncOffline()}>{app.t('offline.sync')}</button
      >
    {/if}
    {#if app.system?.provided_quota}
      {@const q = app.system.provided_quota}
      <h3>{app.t('quota.title')}</h3>
      <ul>
        <li>
          {#if q.stored_bytes == null}
            {app.t('quota.notMeasured')}
          {:else if q.storage_bytes_limit != null}
            {app.t('quota.storageOf', {
              used: formatBytes(app.locale, q.stored_bytes),
              limit: formatBytes(app.locale, q.storage_bytes_limit),
            })}
          {:else}
            {app.t('quota.storage', { used: formatBytes(app.locale, q.stored_bytes) })}
          {/if}
        </li>
        <li>
          {q.requests_per_day_limit != null
            ? app.t('quota.requestsOf', {
                used: num.format(q.requests_today),
                limit: num.format(q.requests_per_day_limit),
              })
            : app.t('quota.requests', { used: num.format(q.requests_today) })}
        </li>
      </ul>
    {/if}
    <h3>{app.t('offline.usage')}</h3>
    {#if usage && usage.length > 0}
      <dl>
        {#each usage as u (u.root_id)}
          <dt>{u.display_name}</dt>
          <dd>
            {app.t('offline.usageValue', {
              requests: num.format(u.requests),
              down: formatBytes(app.locale, u.bytes_downloaded),
              up: formatBytes(app.locale, u.bytes_uploaded),
            })}
          </dd>
        {/each}
      </dl>
    {:else if usage}
      <p class="lead">{app.t('offline.usageNone')}</p>
    {/if}
  </details>
  <details class="perf" aria-label={app.t('integrity.title')}>
    <summary>{app.t('integrity.title')}</summary>
    <p class="lead">{app.t('integrity.lead')}</p>
    <label class="choice">
      <input type="checkbox" bind:checked={verifyContent} />
      {app.t('integrity.verify')}
    </label>
    <div class="row">
      <button
        class="button small"
        type="button"
        disabled={!app.libraryId || (check !== undefined && isActive(check))}
        onclick={() => void app.startIntegrityCheck(verifyContent)}>{app.t('integrity.start')}</button
      >
      {#if check && isActive(check)}
        <span class="lead" role="status">{app.t('integrity.running', { processed: num.format(check.processed) })}</span>
      {/if}
    </div>
    {#if check && !isActive(check)}
      {#if report === null}
        <p class="error-text" role="alert">{app.t('integrity.unavailable')}</p>
      {:else if report && report.counts.length === 0}
        <p class="lead" role="status">{app.t('integrity.clean', { time: when(check.finished_at) })}</p>
      {:else if report}
        {@const total = report.counts.reduce((sum, c) => sum + c.count, 0)}
        <p class="lead">{app.t('integrity.summary', { time: when(check.finished_at) })}</p>
        <dl>
          {#each report.counts as c (c.kind)}
            <dt>{app.t(`integrity.kind.${c.kind}`)}</dt>
            <dd>{num.format(c.count)}</dd>
          {/each}
        </dl>
        <ul class="findings" aria-label={app.t('integrity.title')}>
          {#each report.findings as f, i (i)}
            <li>
              <strong>{app.t(`integrity.kind.${f.kind}`)}</strong>
              {#if f.relative_path}<span class="path">{app.folderName(f.storage_root_id ?? null)}/{f.relative_path}</span
                >{:else if f.storage_root_id}<span class="path">{app.folderName(f.storage_root_id)}</span>{/if}
              <span class="hint" title={f.suggestion}>{app.t(`integrity.hint.${f.kind}`)}</span>
            </li>
          {/each}
        </ul>
        {#if total > report.findings.length}
          <p class="lead">{app.t('integrity.more', { shown: report.findings.length, count: num.format(total) })}</p>
        {/if}
      {/if}
    {/if}
  </details>
  <p class="about">
    {app.t('about.license')}
    <a href={SOURCE_URL} target="_blank" rel="noopener noreferrer">{app.t('about.source')}</a>
  </p>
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
  .perf h3 {
    margin: var(--space-4) 0 var(--space-1);
    font-size: inherit;
    font-weight: 600;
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
  .about {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
  }
  .row {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    margin: var(--space-2) 0;
  }
  .findings {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 240px;
    overflow: auto;
    font-size: 13px;
    display: grid;
    gap: var(--space-2);
  }
  .findings li {
    display: grid;
    gap: 2px;
  }
  .path {
    font-family: var(--mono);
    overflow-wrap: anywhere;
  }
  .hint {
    color: var(--muted);
  }
</style>
