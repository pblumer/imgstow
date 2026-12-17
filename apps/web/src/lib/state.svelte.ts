// Application state of the web UI (Svelte 5 runes). Components read from and
// call into this single object; all server access goes through `api`.
import { SvelteSet } from 'svelte/reactivity';
import { Api, ApiError, accessKeyFromHash, isActive } from './api';
import type { AssetDetail, AssetSummary, Job, JobItemIssue, Library, StorageRoot, SystemInfo } from './api-types';
import { detectLocale, translate, translatePlural, type Params, type PluralKey } from './i18n';
import type { Locale, MessageKey } from './messages';
import { DEFAULTS, STORAGE_KEY, parseSettings, type Settings } from './settings';

export type Phase = 'loading' | 'unreachable' | 'signin' | 'onboarding' | 'ready';

const PAGE = 300;
const POLL_MS = 1000;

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
  /** Jobs for which cancellation was requested and that still run. */
  readonly cancelling = new SvelteSet<string>();

  /** Loaded part of the timeline (keyset pages, newest first). */
  assets = $state.raw<AssetSummary[]>([]);
  total = $state(0);
  private nextCursor: string | null = null;
  private loadingMore = false;

  selected = $state<number>(-1);
  detail = $state<AssetDetail | null>(null);
  /** Error shown in a banner; cleared by the user. */
  error = $state<string | null>(null);

  private pollTimer: ReturnType<typeof setTimeout> | null = null;
  private detailRequest = 0;

  constructor() {
    this.api.onUnauthenticated = () => {
      this.stopPolling();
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
    this.selected = -1;
    this.detail = null;
    this.assets = [];
    this.total = 0;
    this.nextCursor = null;
    const [folders, jobs] = await Promise.all([this.api.folders(id), this.api.jobs(id)]);
    this.folders = folders;
    this.jobs = jobs;
    await this.reloadAssets();
    if (jobs.some(isActive)) this.schedulePoll();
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
      await this.scan(folder.id);
      return null;
    } catch (err) {
      return this.describeError(err);
    }
  }

  async scan(folder: string): Promise<void> {
    try {
      const job = await this.api.startScan(folder);
      this.jobs = [job, ...this.jobs.filter((j) => j.id !== job.id)];
      this.schedulePoll();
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

  issues(job: string): Promise<JobItemIssue[]> {
    return this.api.jobIssues(job);
  }

  // ----- timeline ------------------------------------------------------------

  /** Reloads the timeline from the start, keeping as many items as were loaded. */
  async reloadAssets(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    const keep = Math.max(PAGE, this.assets.length);
    const selectedId = this.assets[this.selected]?.id;
    let items: AssetSummary[] = [];
    let cursor: string | null = null;
    let total: number;
    do {
      const page = await this.api.assets(library, cursor, PAGE);
      if (library !== this.libraryId) return;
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
    try {
      const page = await this.api.assets(library, this.nextCursor, PAGE);
      if (library !== this.libraryId) return;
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

  // ----- job polling ---------------------------------------------------------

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
      const jobs = await this.api.jobs(library);
      if (library !== this.libraryId) return;
      const finished = this.jobs.some((old) => isActive(old) && !jobs.find((j) => j.id === old.id && isActive(j)));
      this.jobs = jobs;
      for (const id of [...this.cancelling]) {
        if (!jobs.some((j) => j.id === id && isActive(j))) this.cancelling.delete(id);
      }
      // Show new items while the scan runs (onboarding promise) and once at the end.
      await this.reloadAssets();
      if (finished) this.folders = await this.api.folders(library);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 401)) this.error = this.describeError(err);
    }
    if (this.jobs.some(isActive)) this.schedulePoll();
  }
}

export const app = new AppState();
