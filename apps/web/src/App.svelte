<script lang="ts">
  import { onMount } from 'svelte';
  import { app } from './lib/state.svelte';
  import AddFolderDialog from './components/AddFolderDialog.svelte';
  import AddS3Dialog from './components/AddS3Dialog.svelte';
  import AssetGrid from './components/AssetGrid.svelte';
  import DetailsPanel from './components/DetailsPanel.svelte';
  import Icon from './components/Icon.svelte';
  import ChangeDialogs from './components/ChangeDialogs.svelte';
  import IssuesDialog from './components/IssuesDialog.svelte';
  import JobHistoryDialog from './components/JobHistoryDialog.svelte';
  import Onboarding from './components/Onboarding.svelte';
  import SettingsDialog from './components/SettingsDialog.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import Setup from './components/Setup.svelte';
  import SignIn from './components/SignIn.svelte';
  import SharedView from './components/SharedView.svelte';
  import StatusBar from './components/StatusBar.svelte';
  import Viewer from './components/Viewer.svelte';
  import Editor from './components/Editor.svelte';
  import VideoEditor from './components/VideoEditor.svelte';
  import TopBar from './components/TopBar.svelte';
  import ViewHeader from './components/ViewHeader.svelte';
  import AlbumDialog from './components/AlbumDialog.svelte';
  import SmartAlbumDialog from './components/SmartAlbumDialog.svelte';
  import TrashDialog from './components/TrashDialog.svelte';
  import ImportDialog from './components/ImportDialog.svelte';
  import DuplicatesDialog from './components/DuplicatesDialog.svelte';
  import SimilarDialog from './components/SimilarDialog.svelte';
  import MapView from './components/MapView.svelte';
  import ExportDialog from './components/ExportDialog.svelte';
  import PhotoExportDialog from './components/PhotoExportDialog.svelte';
  import VideoExportDialog from './components/VideoExportDialog.svelte';
  import TransferDialog from './components/TransferDialog.svelte';
  import ApplyPresetDialog from './components/ApplyPresetDialog.svelte';
  import ApplyExportDialog from './components/ApplyExportDialog.svelte';
  import ScanRulesDialog from './components/ScanRulesDialog.svelte';

  let addFolder: AddFolderDialog | undefined = $state();
  let addS3: AddS3Dialog | undefined = $state();
  let importDialog: ImportDialog | undefined = $state();
  let dropping = $state(false);
  let duplicatesDialog: DuplicatesDialog | undefined = $state();
  let similarDialog: SimilarDialog | undefined = $state();
  let exportDialog: ExportDialog | undefined = $state();
  let applyExportDialog: ApplyExportDialog | undefined = $state();
  let albumDialog: AlbumDialog | undefined = $state();
  let smartDialog: SmartAlbumDialog | undefined = $state();
  let settings: SettingsDialog | undefined = $state();
  let issues: IssuesDialog | undefined = $state();
  let history: JobHistoryDialog | undefined = $state();
  let rulesDialog: ScanRulesDialog | undefined = $state();

  $effect(() => {
    document.documentElement.dataset.theme = app.settings.theme;
    document.documentElement.lang = app.locale;
  });

  onMount(() => {
    void app.start();
    // Narrow screens get the details as an overlay (UX-08).
    const narrow = window.matchMedia?.('(max-width: 900px)');
    if (!narrow) return;
    const follow = () => (app.compact = narrow.matches);
    follow();
    narrow.addEventListener('change', follow);
    return () => narrow.removeEventListener('change', follow);
  });

  // The drawer closes once a view was chosen in it.
  $effect(() => {
    void app.view;
    app.navOpen = false;
  });

  function onWindowKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    if (app.navOpen) app.navOpen = false;
    else if (app.compact && app.detailsOverlay) app.detailsOverlay = false;
    else return;
    event.preventDefault();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

{#if app.phase === 'loading'}
  <p class="center muted" role="status">{app.t('common.loading')}</p>
{:else if app.phase === 'unreachable'}
  <div class="center">
    <p role="alert">{app.t('common.unreachable')}</p>
    <button class="button" type="button" onclick={() => void app.start()}>{app.t('common.retry')}</button>
  </div>
{:else if app.phase === 'incompatible'}
  <div class="center">
    <p role="alert">{app.t('common.incompatible', { version: app.serverVersion ?? '?' })}</p>
    <button class="button" type="button" onclick={() => location.reload()}>{app.t('common.reload')}</button>
  </div>
{:else if app.phase === 'signin'}
  <SignIn />
{:else if app.phase === 'setup'}
  <Setup />
{:else if app.phase === 'onboarding'}
  <Onboarding />
{:else if app.phase === 'shared'}
  <SharedView />
{:else}
  <div
    class="shell"
    role="presentation"
    ondragover={(e) => {
      if (e.dataTransfer?.types.includes('Files')) {
        e.preventDefault();
        dropping = true;
      }
    }}
    ondragleave={(e) => {
      if (e.relatedTarget === null) dropping = false;
    }}
    ondrop={(e) => {
      if (!e.dataTransfer?.files.length) return;
      e.preventDefault();
      dropping = false;
      void importDialog?.open([...e.dataTransfer.files]);
    }}
  >
    {#if dropping}
      <div class="drop-hint" aria-hidden="true">{app.t('import.dropToImport')}</div>
    {/if}
    <TopBar onSettings={() => settings?.open()} />
    {#if app.disconnected}
      <div class="banner" role="alert">
        <Icon name="warning" size={16} />
        <span>{app.t('common.disconnected')}</span>
      </div>
    {/if}
    {#if app.error}
      <div class="banner" role="alert">
        <Icon name="warning" size={16} />
        <span>{app.t('common.error', { message: app.error })}</span>
        <button class="icon-button" type="button" aria-label={app.t('common.close')} onclick={() => (app.error = null)}>
          <Icon name="close" size={16} />
        </button>
      </div>
    {/if}
    <div class="notice" role="status" aria-live="polite">
      {#if app.notice}<span>{app.notice}</span>{/if}
    </div>
    <div class="main" class:nav-open={app.navOpen}>
      {#if app.navOpen || (app.compact && app.detailsOverlay)}
        <button
          class="scrim"
          class:for-details={!app.navOpen}
          type="button"
          tabindex="-1"
          aria-label={app.t('common.close')}
          onclick={() => {
            app.navOpen = false;
            app.detailsOverlay = false;
          }}
        ></button>
      {/if}
      <Sidebar
        onAddFolder={() => addFolder?.open()}
        onAddS3={() => addS3?.open()}
        onImport={() => void importDialog?.open()}
        onDuplicates={() => void duplicatesDialog?.open()}
        onSimilar={() => void similarDialog?.open()}
        onExport={() => void exportDialog?.open()}
        onNewAlbum={(kind, parent) => albumDialog?.create(kind, parent)}
        onEditAlbum={(album) => albumDialog?.edit(album)}
        onNewSmartAlbum={() => smartDialog?.create()}
        onEditSmartAlbum={(smart) => smartDialog?.edit(smart)}
        onFolderRules={(folder) => rulesDialog?.open(folder)}
      />
      <main class="content">
        <ViewHeader
          onEditAlbum={(album) => albumDialog?.edit(album)}
          onEditSmartAlbum={(smart) => smartDialog?.edit(smart)}
        />
        <div class="grid-area">
          {#if app.view.kind === 'map'}
            <MapView onSettings={() => settings?.open()} />
          {:else}
            <AssetGrid onAddFolder={() => addFolder?.open()} />
          {/if}
        </div>
      </main>
      {#if app.detailsVisible}
        <DetailsPanel />
      {/if}
    </div>
    <StatusBar onIssues={(job) => void issues?.open(job)} onHistory={() => void history?.open()} />
    <Viewer />
    <Editor />
    <VideoEditor />
  </div>
  <AddFolderDialog bind:this={addFolder} />
  <AddS3Dialog bind:this={addS3} />
  <AlbumDialog bind:this={albumDialog} />
  <SmartAlbumDialog bind:this={smartDialog} />
  <TrashDialog />
  <ImportDialog bind:this={importDialog} />
  <DuplicatesDialog bind:this={duplicatesDialog} />
  <SimilarDialog bind:this={similarDialog} />
  <ExportDialog bind:this={exportDialog} onApply={() => applyExportDialog?.open()} />
  <ApplyExportDialog bind:this={applyExportDialog} />
  <PhotoExportDialog />
  <VideoExportDialog />
  <TransferDialog />
  <ApplyPresetDialog />
  <ScanRulesDialog bind:this={rulesDialog} />
  <SettingsDialog bind:this={settings} />
  <IssuesDialog bind:this={issues} />
  <ChangeDialogs />
  <JobHistoryDialog bind:this={history} onIssues={(job) => void issues?.open(job)} />
{/if}

<style>
  .drop-hint {
    position: fixed;
    inset: var(--space-4);
    z-index: 50;
    display: grid;
    place-items: center;
    border: 2px dashed var(--accent);
    border-radius: 12px;
    background: color-mix(in srgb, var(--bg, #fff) 80%, transparent);
    font-weight: 600;
    pointer-events: none;
  }
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .main {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .content {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .grid-area {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .banner {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-3) var(--space-1) var(--space-4);
    background: var(--surface-2);
    color: var(--danger);
    border-bottom: 1px solid var(--border);
  }
  .notice {
    position: fixed;
    left: 50%;
    bottom: 44px;
    transform: translateX(-50%);
    z-index: 20;
    pointer-events: none;
  }
  .notice span {
    display: inline-block;
    padding: var(--space-2) var(--space-4);
    border-radius: 999px;
    background: var(--text);
    color: var(--surface);
    font-size: 13px;
    box-shadow: 0 4px 16px rgb(0 0 0 / 0.2);
  }
  .banner span {
    flex: 1;
    color: var(--text);
  }
  .center {
    min-height: 100%;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: var(--space-3);
  }
  .muted {
    color: var(--muted);
    margin: 0;
  }
  /* Narrow screens (UX-08): details over the grid, the sidebar as a drawer. */
  .scrim {
    display: none;
    position: fixed;
    inset: var(--bar-height) 0 0 0;
    z-index: 39;
    border: 0;
    padding: 0;
    background: rgb(0 0 0 / 0.35);
  }
  @media (max-width: 900px) {
    .main :global(.details) {
      position: fixed;
      z-index: 40;
      top: var(--bar-height);
      right: 0;
      bottom: 0;
      width: min(360px, 92vw);
      box-shadow: -8px 0 24px rgb(0 0 0 / 0.2);
    }
    .scrim.for-details {
      display: block;
    }
  }
  @media (max-width: 640px) {
    .main :global(.sidebar) {
      display: none;
    }
    .main.nav-open :global(.sidebar) {
      display: grid;
      position: fixed;
      z-index: 40;
      top: var(--bar-height);
      left: 0;
      bottom: 0;
      width: min(320px, 86vw);
      box-shadow: 8px 0 24px rgb(0 0 0 / 0.2);
    }
    .scrim {
      display: block;
    }
  }
</style>
