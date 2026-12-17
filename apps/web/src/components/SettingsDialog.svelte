<script lang="ts">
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
</style>
