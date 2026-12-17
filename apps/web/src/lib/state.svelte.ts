// Application state of the web UI (Svelte 5 runes). Components read from and
// call into this single object; all server access goes through `api`.
import { SvelteSet } from 'svelte/reactivity';
import { Api, ApiError, accessKeyFromHash, eventsUrl, isActive, upsertJob, type AssetFilter } from './api';
import type {
  AssetDetail,
  AssetSummary,
  FolderNode,
  Job,
  JobItemIssue,
  Library,
  StorageRoot,
  SystemInfo,
} from './api-types';
import { detectLocale, translate, translatePlural, type Params, type PluralKey } from './i18n';
import type { Locale, MessageKey } from './messages';
import { DEFAULTS, STORAGE_KEY, parseSettings, type Settings } from './settings';
import { ancestors } from './tree';

/** What the grid shows: the whole library or one folder of a referenced folder. */
export type View = { kind: 'all' } | { kind: 'folder'; folder: string; path: string };

export type Phase = 'loading' | 'unreachable' | 'signin' | 'onboarding' | 'ready';

const PAGE = 300;
const POLL_MS = 1000;
/** Jobs kept in memory: enough for the status bar, more once the history is open. */
const RECENT_JOBS = 20;
export const HISTORY_JOBS = 100;
/** While a scan runs, the grid and the folder tree are refreshed at most this often. */
const REFRESH_MS = 1500;

function readStoredSettings(): Settings {
  try {
    return parseSettings(localStorage.getItem(STORAGE_KEY));
  } catch {
    return { ...DEFAULTS };
  }
}

export class AppState {
  readonly api = new Api();

  phase = $state<Phase>('loading');
  settings = $state<Settings>(readStoredSettings());
  locale = $derived<Locale>(this.settings.locale ?? detectLocale(navigator.languages));

  system = $state<SystemInfo | null>(null);
  libraries = $state<Library[]>([]);
  libraryId = $state<string | null>(null);
  folders = $state<StorageRoot[]>([]);
  jobs = $state<Job[]>([]);
  /** Real folder structure per referenced folder (storage root id). */
  trees = $state<Record<string, FolderNode[]>>({});
  /** Expanded tree nodes, keyed `${folder}:${path}`. */
  readonly expanded = new SvelteSet<string>();
  view = $state<View>({ kind: 'all' });
  /** Jobs for which cancellation was requested and that still run. */
  readonly cancelling = new SvelteSet<string>();

  /** Loaded part of the timeline (keyset pages, newest first). */
  assets = $state.raw<AssetSummary[]>([]);
  total = $state(0);
  private nextCursor: string | null = null;
  private loadingMore = false;
  /** Increases with every change of library or view; stale responses are dropped. */
  private generation = 0;

  selected = $state<number>(-1);
  detail = $state<AssetDetail | null>(null);
  /** Error shown in a banner; cleared by the user. */
  error = $state<string | null>(null);

  private pollTimer: ReturnType<typeof setTimeout> | null = null;
  private jobLimit = RECENT_JOBS;
  /** Job events of the open library; polling is the fallback without it. */
  private events: EventSource | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;
  private detailRequest = 0;

  constructor() {
    this.api.onUnauthenticated = () => {
      this.stopPolling();
      this.disconnectEvents();
      this.phase = 'signin';
    };
  }

  // ----- texts ---------------------------------------------------------------

  t = (key: MessageKey, params?: Params): string => translate(this.locale, key, params);
  tp = (key: PluralKey, count: number, params?: Params): string => translatePlural(this.locale, key, count, params);

  describeError(err: unknown): string {
    if (err instanceof ApiError) {
      if (err.code === 'network') return this.t('common.unreachable');
      return err.message;
    }
    return String(err);
  }

  // ----- settings ------------------------------------------------------------

  updateSettings(patch: Partial<Settings>): void {
    this.settings = { ...this.settings, ...patch };
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(this.settings));
    } catch {
      // Storage may be unavailable (private mode); settings then last for the session.
    }
  }

  resetSettings(): void {
    this.updateSettings({ ...DEFAULTS });
  }

  // ----- start-up and session ------------------------------------------------

  async start(): Promise<void> {
    this.phase = 'loading';
    try {
      const key = accessKeyFromHash(location.hash);
      if (key) {
        // Remove the key from the address bar and history before anything else.
        history.replaceState(null, '', location.pathname + location.search);
        try {
          await this.api.signIn(key);
        } catch (err) {
          if (!(err instanceof ApiError) || err.code === 'network') throw err;
        }
      }
      const session = await this.api.session();
      if (!session.authenticated) {
        this.phase = 'signin';
        return;
      }
      await this.loadAfterSignIn();
    } catch (err) {
      this.phase = err instanceof ApiError && err.code === 'network' ? 'unreachable' : 'signin';
    }
  }

  /** Returns an error text, or null on success. */
  async signIn(key: string): Promise<string | null> {
    try {
      await this.api.signIn(key.trim());
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) return this.t('signin.invalid');
      if (err instanceof ApiError && err.status === 429) return this.t('signin.tooMany');
      return this.describeError(err);
    }
    await this.loadAfterSignIn();
    return null;
  }

  async signOut(): Promise<void> {
    this.stopPolling();
    this.disconnectEvents();
    try {
      await this.api.signOut();
    } finally {
      this.phase = 'signin';
    }
  }

  private async loadAfterSignIn(): Promise<void> {
    const [system, libraries] = await Promise.all([this.api.system(), this.api.libraries()]);
    this.system = system;
    this.libraries = libraries;
    const first = libraries[0];
    if (!first) {
      this.phase = 'onboarding';
      return;
    }
    await this.openLibrary(first.id);
    this.phase = 'ready';
  }

  // ----- library -------------------------------------------------------------

  get library(): Library | null {
    return this.libraries.find((l) => l.id === this.libraryId) ?? null;
  }

  folderName(id: string | null | undefined): string {
    return this.folders.find((f) => f.id === id)?.display_name ?? '';
  }

  async openLibrary(id: string): Promise<void> {
    this.libraryId = id;
    this.view = { kind: 'all' };
    this.trees = {};
    this.resetTimeline();
    const [folders, jobs] = await Promise.all([this.api.folders(id), this.api.jobs(id, this.jobLimit)]);
    this.folders = folders;
    this.jobs = jobs;
    for (const folder of folders) this.expanded.add(`${folder.id}:`);
    this.connectEvents(id);
    await Promise.all([this.reloadAssets(), this.loadTrees()]);
    if (jobs.some(isActive) && !this.events) this.schedulePoll();
  }

  /** Onboarding: creates the library and, if a path is given, adds and scans it. */
  async setUp(name: string, path: string | null): Promise<string | null> {
    try {
      const library = await this.api.createLibrary(name);
      this.libraries = [...this.libraries, library];
      await this.openLibrary(library.id);
      this.phase = 'ready';
    } catch (err) {
      return this.describeError(err);
    }
    return path ? this.addFolder(path) : null;
  }

  /** Adds a folder and starts its first scan. Returns an error text or null. */
  async addFolder(path: string): Promise<string | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const folder = await this.api.addFolder(library, path.trim());
      this.folders = [...this.folders, folder];
      this.expanded.add(`${folder.id}:`);
      await this.scan(folder.id);
      return null;
    } catch (err) {
      return this.describeError(err);
    }
  }

  async scan(folder: string): Promise<void> {
    try {
      const job = await this.api.startScan(folder);
      this.jobs = upsertJob(this.jobs, job);
      if (!this.events) this.schedulePoll();
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  async cancel(job: string): Promise<void> {
    this.cancelling.add(job);
    try {
      await this.api.cancelJob(job);
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  issues(job: string, limit: number): Promise<JobItemIssue[]> {
    return this.api.jobIssues(job, limit);
  }

  /** Loads the longer job list for the history; events keep it current. */
  async loadJobHistory(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    this.jobLimit = HISTORY_JOBS;
    try {
      const jobs = await this.api.jobs(library, HISTORY_JOBS);
      if (library === this.libraryId) this.jobs = jobs;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  // ----- views and folders ---------------------------------------------------

  get filter(): AssetFilter | null {
    const view = this.view;
    return view.kind === 'folder'
      ? { folder: view.folder, path: view.path, recursive: this.settings.includeSubfolders }
      : null;
  }

  isCurrent(folder: string, path: string): boolean {
    return this.view.kind === 'folder' && this.view.folder === folder && this.view.path === path;
  }

  /** The tree node of the current folder view, if any. */
  get currentNode(): FolderNode | null {
    const view = this.view;
    if (view.kind !== 'folder') return null;
    return this.trees[view.folder]?.find((n) => n.path === view.path) ?? null;
  }

  async showAll(): Promise<void> {
    this.view = { kind: 'all' };
    this.resetTimeline();
    await this.reloadAssets();
  }

  async showFolder(folder: string, path: string): Promise<void> {
    this.view = { kind: 'folder', folder, path };
    for (const p of ancestors(path)) this.expanded.add(`${folder}:${p}`);
    this.resetTimeline();
    await this.reloadAssets();
  }

  async setIncludeSubfolders(value: boolean): Promise<void> {
    this.updateSettings({ includeSubfolders: value });
    if (this.view.kind === 'folder') {
      this.resetTimeline();
      await this.reloadAssets();
    }
  }

  toggleExpanded(folder: string, path: string): void {
    const key = `${folder}:${path}`;
    if (this.expanded.has(key)) this.expanded.delete(key);
    else this.expanded.add(key);
  }

  async loadTrees(): Promise<void> {
    const library = this.libraryId;
    const folders = this.folders;
    try {
      const trees = await Promise.all(folders.map((f) => this.api.folderTree(f.id)));
      if (library !== this.libraryId) return;
      this.trees = Object.fromEntries(folders.map((f, i) => [f.id, trees[i] ?? []]));
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  private resetTimeline(): void {
    this.generation++;
    this.selected = -1;
    this.detail = null;
    this.assets = [];
    this.total = 0;
    this.nextCursor = null;
    this.loadingMore = false;
  }

  // ----- timeline ------------------------------------------------------------

  /** Reloads the timeline from the start, keeping as many items as were loaded. */
  async reloadAssets(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    const generation = this.generation;
    const filter = this.filter;
    const keep = Math.max(PAGE, this.assets.length);
    const selectedId = this.assets[this.selected]?.id;
    let items: AssetSummary[] = [];
    let cursor: string | null = null;
    let total: number;
    do {
      const page = await this.api.assets(library, cursor, PAGE, filter);
      if (generation !== this.generation) return;
      items = items.concat(page.items);
      cursor = page.next_cursor ?? null;
      total = page.total;
    } while (cursor && items.length < keep);
    this.assets = items;
    this.total = total;
    this.nextCursor = cursor;
    if (selectedId) this.selected = items.findIndex((a) => a.id === selectedId);
  }

  /** Loads the next page when the grid scrolls near the end of the loaded items. */
  async ensureLoaded(index: number): Promise<void> {
    const library = this.libraryId;
    if (!library || this.loadingMore || !this.nextCursor || index < this.assets.length - PAGE / 2) return;
    this.loadingMore = true;
    const generation = this.generation;
    try {
      const page = await this.api.assets(library, this.nextCursor, PAGE, this.filter);
      if (generation !== this.generation) return;
      this.assets = this.assets.concat(page.items);
      this.total = page.total;
      this.nextCursor = page.next_cursor ?? null;
    } catch (err) {
      this.error = this.describeError(err);
    } finally {
      this.loadingMore = false;
    }
  }

  async select(index: number): Promise<void> {
    const asset = this.assets[index];
    if (!asset) return;
    this.selected = index;
    const request = ++this.detailRequest;
    try {
      const detail = await this.api.asset(asset.id);
      if (request === this.detailRequest) this.detail = detail;
    } catch (err) {
      if (request === this.detailRequest) this.detail = null;
      this.error = this.describeError(err);
    }
  }

  // ----- job events (server-sent events, polling as fallback) ---------------

  private connectEvents(library: string): void {
    this.disconnectEvents();
    if (typeof EventSource === 'undefined') return;
    const source = new EventSource(eventsUrl(library));
    let interrupted = false;
    source.addEventListener('job', (event) => {
      const job = JSON.parse((event as MessageEvent<string>).data) as Job;
      this.onJob(library, job);
    });
    // Events were missed (slow client or reconnect): read the state again.
    source.addEventListener('resync', () => void this.poll());
    source.addEventListener('open', () => {
      if (interrupted) void this.poll();
      interrupted = false;
    });
    source.addEventListener('error', () => {
      interrupted = true;
      if (source.readyState === EventSource.CLOSED && this.events === source) {
        // Not retried by the browser (e.g. signed out or server gone): poll,
        // which also detects an expired session.
        this.events = null;
        this.schedulePoll();
      }
    });
    this.events = source;
  }

  private disconnectEvents(): void {
    this.events?.close();
    this.events = null;
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
  }

  private onJob(library: string, job: Job): void {
    if (library !== this.libraryId) return;
    const wasActive = this.jobs.some((j) => j.id === job.id && isActive(j));
    this.jobs = upsertJob(this.jobs, job);
    if (!isActive(job)) this.cancelling.delete(job.id);
    if (wasActive && !isActive(job)) {
      // Finished: show the final state at once.
      if (this.refreshTimer) clearTimeout(this.refreshTimer);
      this.refreshTimer = null;
      void this.refreshLibrary(library, true);
    } else if (!this.refreshTimer) {
      this.refreshTimer = setTimeout(() => {
        this.refreshTimer = null;
        void this.refreshLibrary(library, false);
      }, REFRESH_MS);
    }
  }

  /** New items and folders appear while a scan runs (onboarding promise). */
  private async refreshLibrary(library: string, finished: boolean): Promise<void> {
    try {
      await Promise.all([this.reloadAssets(), this.loadTrees()]);
      if (finished && library === this.libraryId) this.folders = await this.api.folders(library);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 401)) this.error = this.describeError(err);
    }
  }

  // ----- job polling (fallback) ---------------------------------------------

  get activeJobs(): Job[] {
    return this.jobs.filter(isActive);
  }

  private schedulePoll(): void {
    if (this.pollTimer) return;
    this.pollTimer = setTimeout(() => void this.poll(), POLL_MS);
  }

  private stopPolling(): void {
    if (this.pollTimer) clearTimeout(this.pollTimer);
    this.pollTimer = null;
  }

  private async poll(): Promise<void> {
    this.pollTimer = null;
    const library = this.libraryId;
    if (!library) return;
    try {
      const jobs = await this.api.jobs(library, this.jobLimit);
      if (library !== this.libraryId) return;
      const finished = this.jobs.some((old) => isActive(old) && !jobs.find((j) => j.id === old.id && isActive(j)));
      this.jobs = jobs;
      for (const id of [...this.cancelling]) {
        if (!jobs.some((j) => j.id === id && isActive(j))) this.cancelling.delete(id);
      }
      // Show new items and folders while the scan runs (onboarding promise) and once at the end.
      await Promise.all([this.reloadAssets(), this.loadTrees()]);
      if (finished) this.folders = await this.api.folders(library);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 401)) this.error = this.describeError(err);
    }
    if (this.jobs.some(isActive) && !this.events) this.schedulePoll();
  }
}

export const app = new AppState();
