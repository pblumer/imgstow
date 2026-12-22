// Application state of the web UI (Svelte 5 runes). Components read from and
// call into this single object; all server access goes through `api`.
import { allows, type Permission } from './access';
import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import {
  Api,
  ApiError,
  accessKeyFromHash,
  eventsUrl,
  isActive,
  mergeJobs,
  serverFits,
  setupTokenFromHash,
  shareTokenFromHash,
  upsertJob,
  type TimelineQuery,
} from './api';
import type {
  SignInMethod,
  User,
  OfflineStatus,
  RootUsage,
  StorageFilter,
  AssetDetail,
  AssetSummary,
  PhotoExportItem,
  VideoExportItem,
  EditPreset,
  FolderNode,
  Job,
  JobItemIssue,
  Album,
  DuplicateSummary,
  MapSettings,
  MapTiles,
  AlbumKind,
  AssetVersion,
  Facets,
  SmartAlbum,
  SmartRule,
  KindFilter,
  Library,
  TagCount,
  IntegrityReport,
  MetricsReport,
  PurgePreview,
  TrashResult,
  ScanFilter,
  S3RootRequest,
  StorageRoot,
  SystemInfo,
  Timeline,
  TimelineOrder,
  Import,
  ImportLayout,
  SharedAlbum,
} from './api-types';
import { detectLocale, localizedError, translate, translatePlural, type Params, type PluralKey } from './i18n';
import type { Locale, MessageKey } from './messages';

/** Marks a tab that opened a share link, so a reload shows the album. */
const SHARED_KEY = 'imgstow.shared';
import { DEFAULTS, STORAGE_KEY, parseSettings, type Settings } from './settings';
import { albumConflict, planMove, type Placed } from './albums';
import { smartConflict } from './smart';
import { markQuery, type Change, type MarkFilter } from './organize';
import { ChangeQueue } from './changes';
import { dayStarts, locate, type GroupBy } from './timeline';
import { ancestors } from './tree';

/** What the grid shows: the whole library or one folder of a referenced folder. */
export type View =
  | { kind: 'all' }
  | { kind: 'folder'; folder: string; path: string }
  | { kind: 'tag'; tag: string }
  | { kind: 'album'; album: string }
  | { kind: 'smart'; smart: string }
  | { kind: 'trash' }
  | { kind: 'map' }
  | { kind: 'place'; area: string };

/** A trash action awaiting confirmation: move, remove for good, or empty. */
export type TrashAction = { kind: 'trash' | 'purge'; ids: string[] } | { kind: 'empty'; count: number };

/** Most media one change may address (the server's limit). */
export const MAX_SELECTION = 5000;
/** Changes to more media than this are confirmed first (count and effect). */
export const CONFIRM_ABOVE = 20;

/** A change waiting for confirmation, or one that met conflicts. */
export interface PendingChange {
  change: Change;
  items: AssetVersion[];
}

export type Phase = 'loading' | 'unreachable' | 'incompatible' | 'signin' | 'setup' | 'onboarding' | 'ready' | 'shared';

/** Items per page; pages are aligned to multiples of PAGE. */
const PAGE = 200;
/** Loaded pages kept around the visible range (about 12 000 items). */
const KEEP_PAGES = 60;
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

/** Pause after typing before the timeline follows the search field. */
const SEARCH_DELAY_MS = 250;
/** How often an unreachable server is asked whether it is back. */
const RECONNECT_MS = 5000;

export class AppState {
  readonly api = new Api();

  phase = $state<Phase>('loading');
  /** The server's version when it does not offer the API of this page. */
  serverVersion = $state<string | null>(null);
  /** The server stopped answering after the app had loaded: what is shown
   * stays, but nothing can be changed until it is back (DEP-03). */
  disconnected = $state(false);
  #reconnect: ReturnType<typeof setInterval> | null = null;
  /** The album a visitor opened with a share link. */
  sharedAlbum = $state<SharedAlbum | null>(null);
  sharedError = $state<string | null>(null);
  /** How this host signs people in: the desktop's access key or accounts (server). */
  signInMethod = $state<SignInMethod>('access_key');
  /** The signed-in account (server only). */
  user = $state<User | null>(null);
  /** The one-time setup token from the setup link of a new server. */
  setupToken = $state<string | null>(null);
  settings = $state<Settings>(readStoredSettings());
  locale = $derived<Locale>(this.settings.locale ?? detectLocale(navigator.languages));

  system = $state<SystemInfo | null>(null);
  libraries = $state<Library[]>([]);
  libraryId = $state<string | null>(null);
  folders = $state<StorageRoot[]>([]);
  jobs = $state<Job[]>([]);
  /** The import shown in the import dialog (plan, progress, result). */
  currentImport = $state.raw<Import | null>(null);
  /** Real folder structure per referenced folder (storage root id). */
  trees = $state<Record<string, FolderNode[]>>({});
  /** Expanded tree nodes, keyed `${folder}:${path}`. */
  readonly expanded = new SvelteSet<string>();
  view = $state<View>({ kind: 'all' });
  /** Jobs for which cancellation was requested and that still run. */
  readonly cancelling = new SvelteSet<string>();

  /** Shape of the current timeline: days with media and their counts. */
  timeline = $state.raw<Timeline | null>(null);
  total = $derived(this.timeline?.total ?? 0);
  /** Kind filter of the grid (not persisted: a reload shows everything again). */
  kind = $state<KindFilter | null>(null);
  /** Minimum stars (0 = any) and mark filter; per session like the kind filter. */
  minRating = $state(0);
  /** Storage filter of the timeline (ADR 0050). */
  storage = $state<StorageFilter | null>(null);
  mark = $state<MarkFilter>('all');
  /** Text in the search field, and the search the timeline shows (debounced). */
  searchInput = $state('');
  search = $state('');
  tags = $state.raw<TagCount[]>([]);
  albums = $state.raw<Album[]>([]);
  smartAlbums = $state.raw<SmartAlbum[]>([]);
  /** Media in the trash (for the sidebar). */
  trashCount = $state(0);
  /** Bit-identical duplicates of the library (LIB-03.5). */
  duplicates = $state<DuplicateSummary | null>(null);
  /** A trash action shown for confirmation. */
  trashAction = $state.raw<TrashAction | null>(null);
  /** A short confirmation (e.g. "3 media added to Rome"), cleared after a few seconds. */
  notice = $state<string | null>(null);
  /** Narrow screens (tablets upright, phones): the details become an overlay (UX-08). */
  compact = $state(false);
  /** The sidebar as a drawer on phones. */
  navOpen = $state(false);
  /** The details over the grid on narrow screens; not kept between visits. */
  detailsOverlay = $state(false);
  /** Selecting with touch: after a long press, taps add and remove media. */
  touchSelecting = $state(false);
  private noticeTimer: ReturnType<typeof setTimeout> | null = null;
  private searchTimer: ReturnType<typeof setTimeout> | null = null;
  /** Album folders collapsed in the sidebar (expanded by default). */
  readonly collapsedAlbums = new SvelteSet<string>();
  /** Selected media by id, with the revision a change will be based on. */
  readonly selection = new SvelteMap<string, number>();
  /** Start of a range selection (Shift). */
  private anchor = -1;
  /** A large change awaiting confirmation. */
  pendingChange = $state.raw<PendingChange | null>(null);
  /** Media changed elsewhere meanwhile; the user decides whether to apply anyway. */
  conflict = $state.raw<PendingChange | null>(null);
  private assetsTimer: ReturnType<typeof setTimeout> | null = null;
  private albumsTimer: ReturnType<typeof setTimeout> | null = null;
  /** Ids from `assets` events collected until the debounced reload. */
  private changedIds: string[] = [];
  private starts: number[] = [];
  /** Loaded pages by page number; any page is reachable directly (day + offset). */
  // Plain collections on purpose: a page load bumps `pagesVersion` once instead
  // of tracking thousands of entries.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private pages = new Map<number, AssetSummary[]>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private readonly pending = new Set<number>();
  /** Bumped when pages change, so readers of assetAt() update. */
  private pagesVersion = $state(0);
  /** Item range the grid currently shows (for reloads during a scan). */
  private wanted = { first: 0, last: -1 };
  /** Increases with every change of library or view; stale responses are dropped. */
  private generation = 0;

  selected = $state<number>(-1);
  detail = $state<AssetDetail | null>(null);
  /** Own changes to media, one after the other. */
  private readonly changes = new ChangeQueue();
  /** The viewer (LIB-02.5): one item of the timeline, or two media side by side. */
  viewer = $state.raw<{ kind: 'single'; index: number } | { kind: 'compare'; assets: [AssetSummary, AssetSummary] } | null>(
    null,
  );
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
    this.api.onReachable = (reachable) => this.setReachable(reachable);
  }

  /** Read-only while the server cannot be reached; asks it every few
   * seconds whether it is back. */
  private setReachable(reachable: boolean): void {
    if (reachable) {
      if (this.#reconnect) clearInterval(this.#reconnect);
      this.#reconnect = null;
      this.disconnected = false;
      return;
    }
    if (this.phase !== 'ready' || this.disconnected) return;
    this.disconnected = true;
    this.#reconnect = setInterval(() => {
      void this.api.health().catch(() => undefined);
    }, RECONNECT_MS);
  }

  // ----- texts ---------------------------------------------------------------

  t = (key: MessageKey, params?: Params): string => translate(this.locale, key, params);
  tp = (key: PluralKey, count: number, params?: Params): string => translatePlural(this.locale, key, count, params);

  describeError(err: unknown): string {
    if (err instanceof ApiError) {
      if (err.code === 'network') return this.t('common.unreachable');
      return localizedError(this.locale, err.code, err.message);
    }
    return String(err);
  }

  // ----- settings ------------------------------------------------------------

  /** Whether the details panel shows: kept per browser on wide screens, an overlay on narrow ones. */
  get detailsVisible(): boolean {
    return this.compact ? this.detailsOverlay : this.settings.detailsOpen;
  }

  toggleDetails(): void {
    if (this.compact) this.detailsOverlay = !this.detailsOverlay;
    else this.updateSettings({ detailsOpen: !this.settings.detailsOpen });
  }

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
      // A page from an older or newer server (e.g. from the browser cache)
      // says so instead of failing somewhere (ADR 0059).
      const health = await this.api.health();
      if (!serverFits(health)) {
        this.serverVersion = health.version;
        this.phase = 'incompatible';
        return;
      }
      if (await this.openSharedLink()) return;
      const setup = setupTokenFromHash(location.hash);
      if (setup) {
        // Like the key: out of the address bar and history at once.
        history.replaceState(null, '', location.pathname + location.search);
        this.setupToken = setup;
      }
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
      this.signInMethod = session.method;
      this.user = session.user ?? null;
      if (!session.authenticated) {
        this.phase = session.method === 'accounts' && session.setup_required ? 'setup' : 'signin';
        return;
      }
      await this.loadAfterSignIn();
    } catch (err) {
      this.phase = err instanceof ApiError && err.code === 'network' ? 'unreachable' : 'signin';
    }
  }

  /** A visitor with a share link (ADR 0057): the album instead of the app.
   * The token leaves the address bar at once; the server keeps it in a
   * cookie for the shared routes, so a reload of this tab still works. */
  async openSharedLink(): Promise<boolean> {
    const token = shareTokenFromHash(location.hash);
    if (token) {
      history.replaceState(null, '', location.pathname + location.search);
      try {
        this.sharedAlbum = await this.api.openShare(token);
        sessionStorage.setItem(SHARED_KEY, '1');
      } catch (err) {
        if (err instanceof ApiError && err.code === 'network') throw err;
        this.sharedAlbum = null;
        this.sharedError = this.describeError(err);
      }
      this.phase = 'shared';
      return true;
    }
    if (sessionStorage.getItem(SHARED_KEY) !== '1') return false;
    try {
      this.sharedAlbum = await this.api.sharedAlbum();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'network') throw err;
      // Revoked, expired or closed: say so instead of showing a sign-in.
      sessionStorage.removeItem(SHARED_KEY);
      this.sharedAlbum = null;
      this.sharedError = this.describeError(err);
    }
    this.phase = 'shared';
    return true;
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

  /** Signs in with an account (server). Returns an error text, or null on success. */
  async signInAccount(username: string, password: string): Promise<string | null> {
    try {
      await this.api.signInAccount(username.trim(), password);
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) return this.t('signin.wrongPassword');
      if (err instanceof ApiError && err.status === 429) return this.t('signin.tooManyAccount');
      return this.describeError(err);
    }
    await this.loadAfterSignIn();
    return null;
  }

  /** Creates the first administrator of a new server. Returns an error text, or null. */
  async setUpServer(token: string, username: string, displayName: string, password: string): Promise<string | null> {
    try {
      await this.api.setUp(token.trim(), username.trim(), displayName.trim(), password);
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) return this.t('setup.invalidToken');
      if (err instanceof ApiError && err.status === 429) return this.t('signin.tooManyAccount');
      if (err instanceof ApiError && err.status === 409) {
        this.phase = 'signin';
        return null;
      }
      return this.describeError(err);
    }
    this.setupToken = null;
    await this.loadAfterSignIn();
    return null;
  }

  async signOut(): Promise<void> {
    this.stopPolling();
    this.disconnectEvents();
    try {
      await this.api.signOut();
    } finally {
      this.user = null;
      this.phase = 'signin';
    }
  }

  private async loadAfterSignIn(): Promise<void> {
    const [system, libraries, session] = await Promise.all([
      this.api.system(),
      this.api.libraries(),
      this.api.session(),
    ]);
    this.signInMethod = session.method;
    this.user = session.user ?? null;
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

  /** Whether the account's role in the open library allows `permission`
   * (ADR 0055). Only hides what the server would refuse. */
  can(permission: Permission): boolean {
    return !this.disconnected && allows(this.library?.role, permission);
  }

  /** Managed storage of the library: folders and buckets imports copy into. */
  get managedFolders(): StorageRoot[] {
    return this.folders.filter((f) => f.access_mode === 'read_write');
  }

  /** Chosen target of imports (ADR 0048); the first managed storage by default. */
  importTargetId = $state<string | null>(null);

  /** The managed storage imports copy into, if set up. */
  get managedFolder(): StorageRoot | undefined {
    const managed = this.managedFolders;
    return managed.find((f) => f.id === this.importTargetId) ?? managed[0];
  }

  // ----- import --------------------------------------------------------------

  /** Sets up the managed folder. Returns an error text or null. */
  async addManagedFolder(path: string): Promise<string | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const folder = await this.api.addManagedFolder(library, path.trim());
      this.folders = [...this.folders, folder];
      await this.loadTrees();
      return null;
    } catch (err) {
      return this.describeError(err);
    }
  }

  /** The import to show when the dialog opens: one that is not done yet. */
  async loadOpenImport(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const imports = await this.api.imports(library);
      this.currentImport = imports.find((i) => ['planning', 'planned', 'copying'].includes(i.status)) ?? null;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** Plans an import (dry run). Returns an error text or null. */
  async planImport(source: string, layout: ImportLayout): Promise<string | null> {
    const library = this.libraryId;
    const target = this.managedFolder;
    if (!library || !target) return null;
    try {
      this.currentImport = await this.api.createImport(library, source.trim(), target.id, layout);
      this.schedulePollWithoutEvents();
      void this.catchUpImport();
      return null;
    } catch (err) {
      return this.describeError(err);
    }
  }

  /**
   * Uploads files from this computer and plans their import (IMP-01): one
   * file after another, then the usual preview. Returns an error text or null;
   * a cancelled upload is discarded.
   */
  async uploadAndPlan(
    files: readonly File[],
    layout: ImportLayout,
    progress: (sent: number, bytes: number) => void,
    signal: AbortSignal,
  ): Promise<string | null> {
    const library = this.libraryId;
    const target = this.managedFolder;
    if (!library || !target || files.length === 0) return null;
    let upload: string | null = null;
    try {
      upload = (await this.api.createUpload(library, target.id)).id;
      let bytes = 0;
      let skipped = 0;
      for (const [i, file] of files.entries()) {
        progress(i, bytes);
        try {
          await this.api.uploadFile(upload, file, file.name, signal);
        } catch (err) {
          // Not a photo or video (e.g. a stray document): leave it out.
          if (!(err instanceof ApiError && err.code === 'unsupported')) throw err;
          skipped += 1;
        }
        bytes += file.size;
      }
      progress(files.length, bytes);
      if (skipped === files.length) {
        void this.api.discardUpload(upload).catch(() => {});
        return this.t('import.noMediaFiles');
      }
      if (skipped > 0) this.showNotice(this.tp('import.skippedFiles', skipped));
      this.currentImport = await this.api.importUpload(upload, layout);
      this.schedulePollWithoutEvents();
      void this.catchUpImport();
      return null;
    } catch (err) {
      if (upload) void this.api.discardUpload(upload).catch(() => {});
      if (signal.aborted) return null;
      return this.describeError(err);
    }
  }

  /** A job was started outside the state (e.g. an export): follow it without events. */
  followNewJob(): void {
    this.schedulePollWithoutEvents();
  }

  async startImport(): Promise<void> {
    const current = this.currentImport;
    if (!current) return;
    try {
      this.currentImport = await this.api.startImport(current.id);
      this.schedulePollWithoutEvents();
      void this.catchUpImport();
    } catch (err) {
      this.error = this.describeError(err);
      await this.refreshImport();
    }
  }

  async discardImport(): Promise<void> {
    const current = this.currentImport;
    if (!current) return;
    try {
      await this.api.discardImport(current.id);
      this.currentImport = null;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /**
   * A fast job can finish before the response that names it arrives; its
   * final event was then not recognised as this import's. Read the import
   * again when its job is already known to be finished.
   */
  private async catchUpImport(): Promise<void> {
    const current = this.currentImport;
    const id = current?.status === 'copying' ? current.copy_job_id : current?.status === 'planning' ? current.plan_job_id : null;
    const job = id ? this.jobs.find((j) => j.id === id) : undefined;
    if (job && !isActive(job)) await this.refreshImport();
  }

  async refreshImport(): Promise<void> {
    const current = this.currentImport;
    if (!current) return;
    try {
      const fresh = await this.api.getImport(current.id);
      if (this.currentImport?.id === fresh.id) this.currentImport = fresh;
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) this.error = this.describeError(err);
    }
  }

  /** The running job of the current import, if any. */
  get importJob(): Job | undefined {
    const current = this.currentImport;
    if (!current) return undefined;
    const id = current.status === 'planning' ? current.plan_job_id : current.copy_job_id;
    return this.jobs.find((j) => j.id === id);
  }

  folderName(id: string | null | undefined): string {
    return this.folders.find((f) => f.id === id)?.display_name ?? '';
  }

  async openLibrary(id: string): Promise<void> {
    this.libraryId = id;
    this.offline = null;
    this.view = { kind: 'all' };
    this.trees = {};
    this.resetTimeline();
    const [folders, jobs] = await Promise.all([this.api.folders(id), this.api.jobs(id, this.jobLimit)]);
    this.folders = folders;
    this.jobs = jobs;
    for (const folder of folders) this.expanded.add(`${folder.id}:`);
    this.connectEvents(id);
    await Promise.all([this.reloadAssets(), this.loadTrees(), this.loadTags(), this.loadAlbums(), this.loadSmartAlbums(), this.loadTrashCount(), this.loadDuplicateSummary()]);
    if (jobs.some(isActive) && !this.events) this.schedulePoll();
  }

  /** Reloads the list of libraries, e.g. after leaving one; opens another
   * when the open one is no longer visible. */
  async refreshLibraries(): Promise<void> {
    const libraries = await this.api.libraries();
    this.libraries = libraries;
    if (libraries.some((l) => l.id === this.libraryId)) return;
    const first = libraries[0];
    if (first) await this.openLibrary(first.id);
    else {
      this.libraryId = null;
      this.phase = 'onboarding';
    }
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

  /** Adds S3 storage and starts its first scan. Returns an error text or null. */
  async addS3Root(request: S3RootRequest): Promise<string | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const root = await this.api.addS3Root(library, request);
      this.folders = [...this.folders, root];
      this.expanded.add(`${root.id}:`);
      await this.scan(root.id);
      return null;
    } catch (err) {
      return this.describeError(err);
    }
  }

  /** Gives the library managed storage in the provided storage (ADR 0065). */
  async addProvidedStorage(name: string | null): Promise<string | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const root = await this.api.addProvidedStorage(library, name);
      this.folders = [...this.folders, root];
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

  /** Runtime metrics of the server (PERF-05), or null when unavailable. */
  /** Starts a read-only integrity check of the library (OPS-01.3). */
  async startIntegrityCheck(verifyContent: boolean): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      // Await first: events that arrived meanwhile must stay in the list.
      const job = await this.api.startIntegrityCheck(library, verifyContent);
      this.jobs = upsertJob(this.jobs, job);
      this.schedulePollWithoutEvents();
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  async integrityReport(job: string): Promise<IntegrityReport | null> {
    try {
      return await this.api.integrityReport(job);
    } catch {
      return null;
    }
  }

  // ----- offline copies (ADR 0050) ---------------------------------------------

  /** What is kept offline in the current library; loaded on demand. */
  offline = $state.raw<OfflineStatus | null>(null);

  async loadOffline(): Promise<OfflineStatus | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const status = await this.api.offlineStatus(library);
      if (library === this.libraryId) this.offline = status;
      return status;
    } catch (err) {
      this.error = this.describeError(err);
      return null;
    }
  }

  /** Keeps the selection (or the given albums) offline, or stops it. */
  async pinOffline(pinned: boolean, albums: string[] = []): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    const assets = albums.length > 0 ? [] : this.targets().map((t) => t.id);
    if (assets.length === 0 && albums.length === 0) return;
    try {
      this.offline = await this.api.pinOffline(library, { assets, albums, pinned });
      this.followJobs();
      const focused = this.detail?.id;
      if (focused) await this.refreshDetail(focused);
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  async syncOffline(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      this.offline = await this.api.syncOffline(library);
      this.followJobs();
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  async loadStorageUsage(): Promise<RootUsage[] | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      return await this.api.storageUsage(library);
    } catch {
      return null;
    }
  }

  async loadMetrics(): Promise<MetricsReport | null> {
    try {
      return await this.api.metrics();
    } catch {
      return null;
    }
  }

  /** Pauses a running scan; it can be resumed where it stopped. */
  async pause(job: string): Promise<void> {
    this.cancelling.add(job);
    try {
      const paused = await this.api.pauseJob(job);
      this.jobs = upsertJob(this.jobs, paused);
    } catch (err) {
      this.cancelling.delete(job);
      this.error = this.describeError(err);
    }
  }

  /** Resumes a paused or interrupted scan as the same job. */
  async resume(job: string): Promise<void> {
    try {
      const resumed = await this.api.resumeJob(job);
      this.jobs = upsertJob(this.jobs, resumed);
      if (!this.events) this.schedulePoll();
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** Replaces the filter rules and the automatic rescan interval of a folder; returns an error text or null. */
  async setScanSettings(folder: string, filter: ScanFilter, autoScanMinutes: number | null): Promise<string | null> {
    try {
      await this.api.setScanFilter(folder, filter);
      const updated = await this.api.setAutoScan(folder, autoScanMinutes);
      this.folders = this.folders.map((f) => (f.id === updated.id ? updated : f));
      return null;
    } catch (err) {
      return this.describeError(err);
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
      if (library === this.libraryId) this.jobs = mergeJobs(this.jobs, jobs);
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  // ----- views and folders ---------------------------------------------------

  get query(): TimelineQuery {
    const view = this.view;
    return {
      folder:
        view.kind === 'folder'
          ? { folder: view.folder, path: view.path, recursive: this.settings.includeSubfolders }
          : null,
      kind: this.kind,
      order: this.order,
      minRating: this.minRating,
      ...markQuery(this.mark),
      tag: view.kind === 'tag' ? view.tag : null,
      album: view.kind === 'album' ? view.album : null,
      smartAlbum: view.kind === 'smart' ? view.smart : null,
      trash: view.kind === 'trash',
      search: this.search || null,
      area: view.kind === 'place' ? view.area : null,
      storage: this.storage,
    };
  }

  /** True when any filter or a search narrows the current view. */
  get filtering(): boolean {
    return this.kind !== null || this.minRating > 0 || this.mark !== 'all' || this.search !== '' || this.storage !== null;
  }

  /** Typing in the search field: the timeline follows after a short pause. */
  setSearchInput(text: string): void {
    this.searchInput = text;
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = setTimeout(() => void this.applySearch(), SEARCH_DELAY_MS);
  }

  /** Applies the search field now (Enter, or after the pause). */
  async applySearch(): Promise<void> {
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = null;
    const next = this.searchInput.trim().replace(/\s+/g, ' ');
    if (next === this.search) return;
    this.search = next;
    this.resetTimeline();
    await this.reloadAssets();
  }

  async setMinRating(value: number): Promise<void> {
    if (value === this.minRating) return;
    this.minRating = value;
    this.resetTimeline();
    await this.reloadAssets();
  }

  async setStorage(value: StorageFilter | null): Promise<void> {
    if (value === this.storage) return;
    this.storage = value;
    this.resetTimeline();
    await this.reloadAssets();
  }

  async setMark(value: MarkFilter): Promise<void> {
    if (value === this.mark) return;
    this.mark = value;
    this.resetTimeline();
    await this.reloadAssets();
  }

  /** Sidebar "Favourites": the whole library with the favourite mark filter. */
  async showFavorites(): Promise<void> {
    this.view = { kind: 'all' };
    this.mark = 'favorite';
    this.resetTimeline();
    await this.reloadAssets();
  }

  async clearFilters(): Promise<void> {
    this.kind = null;
    this.storage = null;
    this.minRating = 0;
    this.mark = 'all';
    this.searchInput = '';
    this.search = '';
    this.resetTimeline();
    await this.reloadAssets();
  }

  // ----- albums --------------------------------------------------------------

  async loadAlbums(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const albums = await this.api.albums(library);
      if (library !== this.libraryId) return;
      this.albums = albums;
      const view = this.view;
      if (view.kind === 'album' && !albums.some((a) => a.id === view.album)) await this.showAll();
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  // ----- duplicates ----------------------------------------------------------

  async loadDuplicateSummary(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const summary = await this.api.duplicateSummary(library);
      if (library === this.libraryId) this.duplicates = summary;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** After decisions in the duplicates dialog: views, counts and the details panel. */
  async afterDuplicatesResolved(ids: string[]): Promise<void> {
    await this.afterTrashChanged(ids);
  }

  // ----- trash ---------------------------------------------------------------

  async loadTrashCount(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const timeline = await this.api.timeline(library, {
        folder: null,
        kind: null,
        order: 'newest',
        trash: true,
      });
      if (library === this.libraryId) this.trashCount = timeline.total;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  // ----- map (LIB-02.6) -----------------------------------------------------

  /** Where the map's background comes from (loaded with the map). */
  mapSettings = $state<MapSettings | null>(null);
  /** The tile URL this page may load from: the page's security policy is
   *  fixed when it loads, so another provider needs a reload. */
  private pageTiles: string | null | undefined = undefined;

  async loadMapSettings(): Promise<void> {
    try {
      const settings = await this.api.mapSettings();
      if (this.pageTiles === undefined) this.pageTiles = settings.url_template ?? null;
      this.mapSettings = settings;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** The tile URL the map uses now (none offline, or until a reload). */
  get mapTemplate(): string | null {
    const url = this.mapSettings?.url_template ?? null;
    return url !== null && url === this.pageTiles ? url : null;
  }

  /** A provider was chosen that this page cannot load from before a reload. */
  get mapNeedsReload(): boolean {
    const url = this.mapSettings?.url_template ?? null;
    return url !== null && url !== this.pageTiles;
  }

  async setMapTiles(tiles: MapTiles): Promise<void> {
    this.mapSettings = await this.api.setMapTiles(tiles);
  }

  /** The map of the library, with the current filters. */
  showMap(): void {
    this.view = { kind: 'map' };
    this.selection.clear();
  }

  /** The media of a place on the map, as a timeline. */
  async showPlace(area: string): Promise<void> {
    this.view = { kind: 'place', area };
    this.resetTimeline();
    await this.reloadAssets();
  }

  async showTrash(): Promise<void> {
    this.view = { kind: 'trash' };
    if (this.mark === 'favorite') this.mark = 'all';
    this.resetTimeline();
    await this.reloadAssets();
  }

  /** Asks to move the selection (or the focused medium) to the trash. */
  askTrash(): void {
    const ids = this.targets().map((t) => t.id);
    if (ids.length > 0) this.trashAction = { kind: 'trash', ids };
  }

  /** Asks to remove the selection from the catalog for good (trash view only). */
  askPurge(): void {
    const ids = this.targets().map((t) => t.id);
    if (ids.length > 0) this.trashAction = { kind: 'purge', ids };
  }

  askEmptyTrash(): void {
    if (this.trashCount > 0) this.trashAction = { kind: 'empty', count: this.trashCount };
  }

  /** What the pending removal would do to files, or null when unknown. */
  async purgePreview(action: TrashAction): Promise<PurgePreview | null> {
    const library = this.libraryId;
    if (!library || action.kind === 'trash') return null;
    try {
      return await this.api.purgePreview(library, action.kind === 'purge' ? action.ids : null);
    } catch {
      return null;
    }
  }

  /** Notice after removing media for good, with what happened to files. */
  private noticePurge(result: TrashResult): void {
    const parts = [this.tp('trash.purged', result.changed)];
    if (result.files_deleted) parts.push(this.tp('trash.filesDeleted', result.files_deleted));
    if (result.files_kept) parts.push(this.tp('trash.filesKept', result.files_kept));
    this.showNotice(parts.join(' · '));
    if (result.files_failed) this.error = this.tp('trash.filesFailed', result.files_failed);
  }

  /** Runs the confirmed trash action; `deleteFiles` also deletes copies in managed folders. */
  async confirmTrash(deleteFiles = false): Promise<void> {
    const action = this.trashAction;
    this.trashAction = null;
    const library = this.libraryId;
    if (!action || !library) return;
    try {
      if (action.kind === 'trash') {
        const result = await this.api.trash(library, action.ids);
        this.showNotice(this.tp('trash.moved', result.changed));
        await this.afterTrashChanged(action.ids);
      } else if (action.kind === 'purge') {
        const result = await this.api.purge(library, action.ids, deleteFiles);
        this.noticePurge(result);
        await this.afterTrashChanged(action.ids);
      } else {
        const result = await this.api.emptyTrash(library, deleteFiles);
        this.noticePurge(result);
        await this.afterTrashChanged(null);
      }
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** Restores the selection (or the focused medium) from the trash; no confirmation needed. */
  async restoreFromTrash(): Promise<void> {
    const library = this.libraryId;
    const ids = this.targets().map((t) => t.id);
    if (!library || ids.length === 0) return;
    try {
      const result = await this.api.restore(library, ids);
      this.showNotice(this.tp('trash.restored', result.changed));
      await this.afterTrashChanged(ids);
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** The changed media left the view: drop them from selection and details. */
  private async afterTrashChanged(ids: string[] | null): Promise<void> {
    this.selection.clear();
    if (this.detail && (ids === null || ids.includes(this.detail.id))) {
      this.detail = null;
      this.selected = -1;
    }
    await Promise.all([this.reloadAssets(), this.loadTags(), this.loadAlbums(), this.loadTrashCount(), this.loadDuplicateSummary()]);
  }

  async setTrashRetention(days: number): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const updated = await this.api.setTrashRetention(library, days);
      this.libraries = this.libraries.map((l) => (l.id === updated.id ? updated : l));
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  // ----- smart albums ----------------------------------------------------------

  async loadSmartAlbums(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const smart = await this.api.smartAlbums(library);
      if (library !== this.libraryId) return;
      this.smartAlbums = smart;
      const view = this.view;
      if (view.kind === 'smart' && !smart.some((s) => s.id === view.smart)) await this.showAll();
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  smartAlbum(id: string | null | undefined): SmartAlbum | undefined {
    return id ? this.smartAlbums.find((s) => s.id === id) : undefined;
  }

  async showSmartAlbum(smart: string): Promise<void> {
    this.view = { kind: 'smart', smart };
    this.resetTimeline();
    await this.reloadAssets();
  }

  private smartError(err: unknown): string {
    if (err instanceof ApiError && err.status === 409) return this.t(`smart.conflict.${smartConflict(err.message)}`);
    return this.describeError(err);
  }

  private async smartFailure(err: unknown): Promise<string> {
    if (err instanceof ApiError && (err.status === 409 || err.status === 404)) await this.loadSmartAlbums();
    return this.smartError(err);
  }

  /** Creates a smart album and shows it; returns an error message or null. */
  async createSmartAlbum(name: string, rule: SmartRule): Promise<string | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const smart = await this.api.createSmartAlbum(library, name, rule);
      await this.loadSmartAlbums();
      await this.showSmartAlbum(smart.id);
      return null;
    } catch (err) {
      return this.smartError(err);
    }
  }

  /** Renames and/or changes the rule; undefined keeps a part as it is. */
  async updateSmartAlbum(smart: SmartAlbum, name: string | undefined, rule: SmartRule | undefined): Promise<string | null> {
    try {
      await this.api.updateSmartAlbum(smart.id, smart.revision, name, rule);
      await this.loadSmartAlbums();
      if (rule && this.view.kind === 'smart' && this.view.smart === smart.id) {
        this.resetTimeline();
        await this.reloadAssets();
      }
      return null;
    } catch (err) {
      return this.smartFailure(err);
    }
  }

  async deleteSmartAlbum(smart: SmartAlbum): Promise<string | null> {
    try {
      await this.api.deleteSmartAlbum(smart.id, smart.revision);
      await this.loadSmartAlbums();
      return null;
    } catch (err) {
      return this.smartFailure(err);
    }
  }

  /** Media a rule matches now, or null when the rule cannot be checked. */
  async previewRule(rule: SmartRule): Promise<number | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      return (await this.api.previewRule(library, rule)).count;
    } catch {
      return null;
    }
  }

  async facets(): Promise<Facets> {
    const library = this.libraryId;
    if (!library) return { cameras: [], lenses: [], formats: [], import_sources: [] };
    return this.api.facets(library);
  }

  album(id: string | null | undefined): Album | undefined {
    return id ? this.albums.find((a) => a.id === id) : undefined;
  }

  async showAlbum(album: string): Promise<void> {
    this.view = { kind: 'album', album };
    this.resetTimeline();
    await this.reloadAssets();
  }

  toggleAlbumFolder(id: string): void {
    if (this.collapsedAlbums.has(id)) this.collapsedAlbums.delete(id);
    else this.collapsedAlbums.add(id);
  }

  /** A localized message for a failed album change. */
  private albumError(err: unknown): string {
    if (err instanceof ApiError && err.status === 409) return this.t(`album.conflict.${albumConflict(err.message)}`);
    return this.describeError(err);
  }

  /** After a failed change: reload albums when another window changed them. */
  private async albumFailure(err: unknown): Promise<string> {
    if (err instanceof ApiError && (err.status === 409 || err.status === 404)) await this.loadAlbums();
    return this.albumError(err);
  }

  /** Creates an album or folder; returns an error message or null. */
  async createAlbum(name: string, kind: AlbumKind, parent: string | null): Promise<string | null> {
    const library = this.libraryId;
    if (!library) return null;
    try {
      const album = await this.api.createAlbum(library, name, kind, parent);
      if (parent) this.collapsedAlbums.delete(parent);
      await this.loadAlbums();
      if (kind === 'album') await this.showAlbum(album.id);
      return null;
    } catch (err) {
      return this.albumError(err);
    }
  }

  /** Renames and/or moves; `parent` undefined keeps the place. */
  async updateAlbum(album: Album, name: string | undefined, parent: string | null | undefined): Promise<string | null> {
    try {
      await this.api.updateAlbum(album.id, album.revision, name, parent);
      await this.loadAlbums();
      return null;
    } catch (err) {
      return this.albumFailure(err);
    }
  }

  async deleteAlbum(album: Album): Promise<string | null> {
    try {
      await this.api.deleteAlbum(album.id, album.revision);
      await this.loadAlbums();
      return null;
    } catch (err) {
      return this.albumFailure(err);
    }
  }

  /** Adds the selection (or the focused medium) to an album. */
  async addToAlbum(album: string): Promise<void> {
    const ids = this.targets().map((t) => t.id);
    if (ids.length === 0) return;
    try {
      const result = await this.api.changeAlbumItems(album, ids, []);
      if (result.missing.length > 0) this.error = this.tp('change.missing', result.missing.length);
      this.showNotice(this.tp('album.added', result.added, { album: this.album(album)?.name ?? '' }));
      await this.afterAlbumsChanged();
    } catch (err) {
      this.error = this.albumError(err);
    }
  }

  /** Removes the selection from the album shown; the media stay in the library. */
  showNotice(text: string): void {
    this.notice = text;
    if (this.noticeTimer) clearTimeout(this.noticeTimer);
    this.noticeTimer = setTimeout(() => {
      this.notice = null;
      this.noticeTimer = null;
    }, 4000);
  }

  async removeFromAlbum(): Promise<void> {
    const view = this.view;
    if (view.kind !== 'album') return;
    const ids = this.targets().map((t) => t.id);
    if (ids.length === 0) return;
    try {
      await this.api.changeAlbumItems(view.album, [], ids);
      await this.afterAlbumsChanged();
    } catch (err) {
      this.error = this.albumError(err);
    }
  }

  private async afterAlbumsChanged(): Promise<void> {
    const focusedId = this.detail?.id;
    const reload = this.view.kind === 'album' || this.view.kind === 'smart' ? this.reloadAssets() : Promise.resolve();
    await Promise.all([this.loadAlbums(), this.loadSmartAlbums(), reload]);
    if (focusedId) await this.refreshDetail(focusedId);
  }

  async showTag(tag: string): Promise<void> {
    this.view = { kind: 'tag', tag };
    this.resetTimeline();
    await this.reloadAssets();
  }

  async loadTags(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      const tags = await this.api.tags(library);
      if (library === this.libraryId) this.tags = tags;
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  // ----- selection -----------------------------------------------------------

  /** Click or arrow key: only this item is selected and focused. */
  selectOnly(index: number): void {
    const asset = this.assetAt(index);
    if (!asset) return;
    this.selection.clear();
    this.selection.set(asset.id, asset.revision);
    this.anchor = index;
    void this.select(index);
  }

  /** Opens the viewer on an item, or side by side when exactly two are selected. */
  async openViewer(index: number = this.selected): Promise<void> {
    if (this.selection.size === 2) {
      const ids = [...this.selection.keys()];
      const found = await Promise.all(ids.map((id) => this.findLoaded(id)));
      if (found[0] && found[1]) {
        this.viewer = { kind: 'compare', assets: [found[0], found[1]] };
        return;
      }
    }
    if (index < 0 || index >= this.total) return;
    this.viewer = { kind: 'single', index };
  }

  /** Moves the viewer to another item and keeps the grid selection in step. */
  viewAt(index: number): void {
    if (index < 0 || index >= this.total) return;
    this.ensureRange(Math.max(0, index - 20), Math.min(this.total - 1, index + 20));
    this.viewer = { kind: 'single', index };
    this.selectOnly(index);
  }

  closeViewer(): void {
    this.viewer = null;
  }

  /** The medium open in the editor (EDIT-01; videos VID-01.2), above the viewer. */
  editor = $state.raw<AssetSummary | null>(null);

  openEditor(asset: AssetSummary): void {
    this.editor = asset;
  }

  closeEditor(): void {
    this.editor = null;
  }

  /** Photos waiting for the export dialog (EDIT-01); the dialog takes them. */
  photoExport = $state.raw<PhotoExportItem[] | null>(null);

  /** Opens the photo export for the given items, or the selection (videos left out). */
  exportPhotos(items?: PhotoExportItem[]): void {
    const chosen =
      items ??
      this.targets()
        .filter((t) => this.loadedAsset(t.id)?.kind !== 'video')
        .map((t) => ({ asset: t.id }));
    if (chosen.length > 0) this.photoExport = chosen;
  }

  /**
   * Media waiting for the transfer dialog (ADR 0049); the dialog takes them.
   * An empty list opens it for a whole storage root.
   */
  transferAssets = $state.raw<string[] | null>(null);

  /** Opens the transfer dialog for the selection, or for a whole storage root. */
  transfer(all = false): void {
    this.transferAssets = all ? [] : this.targets().map((t) => t.id);
  }

  /** Videos waiting for the video export dialog (VID-01.2); the dialog takes them. */
  videoExport = $state.raw<VideoExportItem[] | null>(null);

  /** Opens the video export for the given items, or the videos in the selection. */
  exportVideos(items?: VideoExportItem[]): void {
    const chosen =
      items ??
      this.targets()
        .filter((t) => this.loadedAsset(t.id)?.kind === 'video')
        .map((t) => ({ asset: t.id }));
    if (chosen.length > 0) this.videoExport = chosen;
  }

  /** Whether the selection (or the shown medium) holds a video. */
  get targetsVideos(): boolean {
    return this.targets().some((t) => this.loadedAsset(t.id)?.kind === 'video');
  }

  /** Edit presets (EDIT-01), sorted by name; loaded when the editor or the apply dialog opens. */
  presets = $state.raw<EditPreset[]>([]);

  async loadPresets(): Promise<void> {
    try {
      this.presets = await this.api.editPresets();
    } catch (err) {
      this.showNotice(this.describeError(err));
    }
  }

  /** Photos waiting for the apply-preset dialog; the dialog takes them. */
  presetTargets = $state.raw<string[] | null>(null);

  /** Opens the apply-preset dialog for the selection (videos left out). */
  choosePreset(): void {
    const chosen = this.targets()
      .filter((t) => this.loadedAsset(t.id)?.kind !== 'video')
      .map((t) => t.id);
    if (chosen.length > 0) this.presetTargets = chosen;
  }

  /** Applies a preset to photos as a job; returns false when it could not start. */
  async applyPreset(preset: string, assets: string[]): Promise<boolean> {
    const library = this.libraryId;
    if (!library) return false;
    try {
      const job = await this.api.applyEditPreset(library, preset, assets, this.t('editor.defaultName'));
      this.jobs = upsertJob(this.jobs, job);
      this.schedulePollWithoutEvents();
      return true;
    } catch (err) {
      this.showNotice(this.describeError(err));
      return false;
    }
  }

  private loadedAsset(id: string): AssetSummary | undefined {
    for (const page of this.pages.values()) {
      const found = page.find((a) => a.id === id);
      if (found) return found;
    }
    return undefined;
  }

  private async findLoaded(id: string): Promise<AssetSummary | undefined> {
    void this.pagesVersion;
    return this.loadedAsset(id);
  }

  /** Ctrl/Cmd+click: adds or removes one item. */
  toggleSelected(index: number): void {
    const asset = this.assetAt(index);
    if (!asset) return;
    if (this.selection.has(asset.id)) this.selection.delete(asset.id);
    else this.selection.set(asset.id, asset.revision);
    this.anchor = index;
    void this.select(index);
  }

  /** Shift+click or Shift+arrow: the range from the anchor; loads unloaded pages of it. */
  async selectRange(index: number, additive = false): Promise<void> {
    const anchor = this.anchor >= 0 ? this.anchor : index;
    const from = Math.min(anchor, index);
    const to = Math.max(anchor, index);
    if (to - from + 1 > MAX_SELECTION) {
      this.error = this.t('select.tooMany', { max: MAX_SELECTION });
      return;
    }
    const generation = this.generation;
    await this.loadPages(from, to);
    if (generation !== this.generation) return;
    if (!additive) this.selection.clear();
    for (let i = from; i <= to; i++) {
      const asset = this.assetAt(i);
      if (asset) this.selection.set(asset.id, asset.revision);
    }
    this.anchor = anchor;
    void this.select(index);
  }

  /** Ctrl+A: everything in the view, up to the batch limit. */
  async selectAll(): Promise<void> {
    if (this.total === 0) return;
    if (this.total > MAX_SELECTION) {
      this.error = this.t('select.tooMany', { max: MAX_SELECTION });
      return;
    }
    this.anchor = 0;
    await this.selectRange(this.total - 1);
  }

  /** Ends selecting with touch: back to the medium in focus, taps open again. */
  endTouchSelection(): void {
    this.touchSelecting = false;
    this.clearSelection();
  }

  clearSelection(): void {
    this.selection.clear();
    const focused = this.assetAt(this.selected);
    if (focused) this.selection.set(focused.id, focused.revision);
  }

  isSelected(id: string): boolean {
    return this.selection.has(id);
  }

  /** Loads all pages of an index range (for range selection), without trimming. */
  private async loadPages(from: number, to: number): Promise<void> {
    const library = this.libraryId;
    const timeline = this.timeline;
    if (!library || !timeline) return;
    const generation = this.generation;
    const query = this.query;
    const missing: number[] = [];
    for (let p = Math.floor(from / PAGE); p <= Math.floor(to / PAGE); p++) if (!this.pages.has(p)) missing.push(p);
    const loaded = await Promise.all(missing.map((p) => this.fetchPage(library, query, timeline, this.starts, p)));
    if (generation !== this.generation) return;
    missing.forEach((p, i) => this.pages.set(p, loaded[i]!));
    if (missing.length > 0) this.pagesVersion++;
  }

  // ----- ratings, flags and tags --------------------------------------------

  /** What a change applies to: the selection, or the focused item. */
  private targets(): AssetVersion[] {
    if (this.selection.size > 0) return [...this.selection].map(([id, revision]) => ({ id, revision }));
    const focused = this.assetAt(this.selected);
    return focused ? [{ id: focused.id, revision: focused.revision }] : [];
  }

  /** The targets with their positions in the view, in view order (loaded ones only). */
  private placedTargets(): Placed[] {
    if (this.selection.size === 0) {
      const focused = this.assetAt(this.selected);
      return focused ? [{ index: this.selected, id: focused.id }] : [];
    }
    const out: Placed[] = [];
    for (const [page, items] of this.pages) {
      items.forEach((a, i) => {
        if (this.selection.has(a.id)) out.push({ index: page * PAGE + i, id: a.id });
      });
    }
    return out.sort((a, b) => a.index - b.index);
  }

  /**
   * Moves the selection (or the focused medium) of the album shown before the
   * item at `target`, or to the end when null (album's own order only).
   */
  async moveInAlbum(target: number | null): Promise<void> {
    const view = this.view;
    if (view.kind !== 'album' || this.order !== 'manual') return;
    const album = this.album(view.album);
    const moving = this.placedTargets();
    if (!album || moving.length === 0) return;
    // The anchor may be just after the moved media: have it loaded.
    const reach = Math.min(this.total - 1, (target ?? this.total) + moving.length);
    if (reach >= 0) await this.loadPages(Math.max(0, target ?? reach), reach);
    const plan = planMove(moving, target, this.total, (i) => this.assetAt(i)?.id);
    if (!plan) return;
    try {
      await this.api.reorderAlbum(album.id, album.revision, plan.items, plan.before);
      this.showNotice(this.tp('album.moved', plan.items.length));
      await this.afterAlbumsChanged();
    } catch (err) {
      this.error = await this.albumFailure(err);
    }
  }

  /** Chooses the album's cover (null: the first medium again). */
  async setAlbumCover(cover: string | null): Promise<void> {
    const view = this.view;
    if (view.kind !== 'album') return;
    const album = this.album(view.album);
    if (!album) return;
    try {
      await this.api.updateAlbum(album.id, album.revision, undefined, undefined, cover);
      this.showNotice(this.t(cover ? 'album.coverSet' : 'album.coverReset'));
      await this.loadAlbums();
    } catch (err) {
      this.error = await this.albumFailure(err);
    }
  }

  /** True when every target that is loaded is a favourite (for the toggle). */
  targetsAllFavorite(): boolean {
    const ids = this.targets().map((t) => t.id);
    if (ids.length === 0) return false;
    if (this.detail && ids.length === 1 && ids[0] === this.detail.id) return this.detail.favorite;
    for (const items of this.pages.values()) {
      for (const a of items) if (!a.favorite && this.selection.has(a.id)) return false;
    }
    return true;
  }

  /** Applies a change to the selection; large selections are confirmed first. */
  async change(change: Change): Promise<void> {
    const items = this.targets();
    if (items.length === 0) return;
    if (items.length > CONFIRM_ABOVE) {
      this.pendingChange = { change, items };
      return;
    }
    await this.apply({ change, items });
  }

  async confirmPending(): Promise<void> {
    const pending = this.pendingChange;
    this.pendingChange = null;
    if (pending) await this.apply(pending);
  }

  /** After a conflict: applies the change on top of the current revisions. */
  async applyDespiteConflict(): Promise<void> {
    const conflict = this.conflict;
    this.conflict = null;
    if (conflict) await this.apply(conflict);
  }

  private async apply({ change, items }: PendingChange): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    try {
      // After any earlier own change, with the revision it confirmed.
      const result = await this.changes.run(items, async (current) => {
        const result = await this.api.changeAssets(library, { ...change, items: current });
        this.changes.learn(result.updated);
        return result;
      });
      for (const v of result.updated) if (this.selection.has(v.id)) this.selection.set(v.id, v.revision);
      for (const id of result.missing) this.selection.delete(id);
      if (result.conflicts.length > 0) this.conflict = { change, items: result.conflicts };
      if (result.missing.length > 0) this.error = this.tp('change.missing', result.missing.length);
      // Conflicting media show their current state, so the choice to apply
      // anyway is made on what is really there (ADR 0060).
      await this.afterAssetsChanged([...result.updated, ...result.conflicts].map((v) => v.id));
    } catch (err) {
      this.error = this.describeError(err);
    }
  }

  /** Reloads what shows changed media: visible pages, tags, the details panel. */
  private async afterAssetsChanged(ids: string[]): Promise<void> {
    const focusedId = this.detail?.id;
    await Promise.all([this.reloadAssets(), this.loadTags(), this.loadTrashCount(), this.loadDuplicateSummary()]);
    if (focusedId && ids.includes(focusedId)) await this.refreshDetail(focusedId);
  }

  private async refreshDetail(id: string): Promise<void> {
    const request = ++this.detailRequest;
    try {
      const detail = await this.api.asset(id);
      if (request === this.detailRequest) this.detail = detail;
    } catch (err) {
      // Removed from the catalog elsewhere: nothing to show any more.
      if (err instanceof ApiError && err.status === 404) {
        if (request === this.detailRequest) this.detail = null;
        return;
      }
      this.error = this.describeError(err);
    }
  }

  async setKind(kind: KindFilter | null): Promise<void> {
    if (kind === this.kind) return;
    this.kind = kind;
    this.resetTimeline();
    await this.reloadAssets();
  }

  /** Order of the current view: albums may follow their own (manual) order. */
  get order(): TimelineOrder {
    return this.view.kind === 'album' && this.settings.albumOrder === 'manual' ? 'manual' : this.settings.order;
  }

  /** Sections of the current view: none in an album's own order. */
  get groupBy(): GroupBy {
    return this.order === 'manual' ? 'none' : this.settings.groupBy;
  }

  async setOrder(order: TimelineOrder): Promise<void> {
    if (order === this.order) return;
    if (order === 'manual') this.updateSettings({ albumOrder: 'manual' });
    else if (this.view.kind === 'album') this.updateSettings({ albumOrder: 'capture', order });
    else this.updateSettings({ order });
    this.resetTimeline();
    await this.reloadAssets();
  }

  setGroupBy(groupBy: GroupBy): void {
    this.updateSettings({ groupBy });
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
    if (this.mark === 'favorite') this.mark = 'all';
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
    this.selection.clear();
    this.anchor = -1;
    this.detail = null;
    this.timeline = null;
    this.starts = [];
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- see `pages`
    this.pages = new Map();
    this.pending.clear();
    this.pagesVersion++;
    this.wanted = { first: 0, last: -1 };
  }

  /** The item at a timeline position, if its page is loaded. */
  assetAt(index: number): AssetSummary | undefined {
    void this.pagesVersion;
    if (index < 0) return undefined;
    return this.pages.get(Math.floor(index / PAGE))?.[index % PAGE];
  }

  private async fetchPage(
    library: string,
    query: TimelineQuery,
    timeline: Timeline,
    starts: number[],
    page: number,
  ): Promise<AssetSummary[]> {
    const at = locate(timeline.days, starts, page * PAGE);
    if (!at) return [];
    return (await this.api.assets(library, query, at, PAGE)).items;
  }

  /**
   * Reads the timeline shape again (view change, scan progress) and the pages
   * the grid shows, then swaps both at once: no flicker, no mixed states.
   */
  async reloadAssets(): Promise<void> {
    const library = this.libraryId;
    if (!library) return;
    const generation = this.generation;
    const query = this.query;
    const selectedId = this.assetAt(this.selected)?.id;
    const timeline = await this.api.timeline(library, query);
    if (generation !== this.generation) return;
    const starts = dayStarts(timeline.days);
    const firstPage = Math.floor(Math.max(0, this.wanted.first) / PAGE);
    const lastPage = Math.floor(Math.max(this.wanted.last, 0) / PAGE);
    const numbers: number[] = [];
    for (let p = firstPage; p <= lastPage && p * PAGE < timeline.total; p++) numbers.push(p);
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- see `pages`
    const pages = new Map<number, AssetSummary[]>();
    await Promise.all(
      numbers.map(async (p) => pages.set(p, await this.fetchPage(library, query, timeline, starts, p))),
    );
    if (generation !== this.generation) return;
    // Page loads started for the previous shape are dropped.
    this.generation++;
    this.timeline = timeline;
    this.starts = starts;
    this.pages = pages;
    this.pending.clear();
    this.pagesVersion++;
    if (selectedId) {
      this.selected = -1;
      for (const [p, items] of pages) {
        const k = items.findIndex((a) => a.id === selectedId);
        if (k >= 0) this.selected = p * PAGE + k;
      }
    }
  }

  /** Loads the pages of the visible item range (random access, one request per page). */
  ensureRange(first: number, last: number): void {
    this.wanted = { first, last };
    const library = this.libraryId;
    const timeline = this.timeline;
    if (!library || !timeline || last < first) return;
    const generation = this.generation;
    const query = this.query;
    const starts = this.starts;
    const from = Math.floor(first / PAGE);
    const to = Math.floor(last / PAGE);
    for (let p = from; p <= to; p++) {
      if (this.pages.has(p) || this.pending.has(p)) continue;
      this.pending.add(p);
      this.fetchPage(library, query, timeline, starts, p)
        .then((items) => {
          if (generation !== this.generation) return;
          this.pages.set(p, items);
          this.trimPages(from, to);
          this.pagesVersion++;
        })
        .catch((err: unknown) => {
          if (generation === this.generation) this.error = this.describeError(err);
        })
        .finally(() => {
          if (generation === this.generation) this.pending.delete(p);
        });
    }
  }

  /** Drops the pages farthest from the visible range when too many are loaded. */
  private trimPages(from: number, to: number): void {
    if (this.pages.size <= KEEP_PAGES) return;
    const distance = (p: number) => (p < from ? from - p : p > to ? p - to : 0);
    const far = [...this.pages.keys()].sort((a, b) => distance(b) - distance(a));
    for (const p of far.slice(0, this.pages.size - KEEP_PAGES)) this.pages.delete(p);
  }

  async select(index: number): Promise<void> {
    const asset = this.assetAt(index);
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
    // Ratings, flags or tags changed (here or in another window).
    source.addEventListener('assets', (event) => {
      const { ids } = JSON.parse((event as MessageEvent<string>).data) as { ids: string[] };
      this.onAssetsEvent(library, ids);
    });
    source.addEventListener('albums', () => {
      if (library !== this.libraryId) return;
      if (this.albumsTimer) clearTimeout(this.albumsTimer);
      this.albumsTimer = setTimeout(() => {
        this.albumsTimer = null;
        void this.afterAlbumsChanged();
      }, 300);
    });
    // Settings, members or roles changed: the role may be another now (ADR 0060).
    source.addEventListener('library', () => {
      if (library === this.libraryId) void this.refreshLibraries().catch(() => undefined);
    });
    source.addEventListener('open', () => {
      if (interrupted) void this.poll();
      interrupted = false;
    });
    source.addEventListener('error', () => {
      interrupted = true;
      if (source.readyState === EventSource.CLOSED && this.events === source) {
        // Not retried by the browser (signed out, removed from the library or
        // server gone): poll, which also detects an expired session, and
        // read the libraries again in case this one is no longer ours.
        this.events = null;
        this.schedulePoll();
        void this.refreshLibraries().catch(() => undefined);
      }
    });
    this.events = source;
  }

  private onAssetsEvent(library: string, ids: string[]): void {
    if (library !== this.libraryId) return;
    this.changedIds.push(...ids);
    if (this.assetsTimer) clearTimeout(this.assetsTimer);
    this.assetsTimer = setTimeout(() => {
      this.assetsTimer = null;
      const changed = this.changedIds;
      this.changedIds = [];
      void this.afterAssetsChanged(changed);
    }, 300);
  }

  private disconnectEvents(): void {
    this.events?.close();
    this.events = null;
    if (this.assetsTimer) clearTimeout(this.assetsTimer);
    this.assetsTimer = null;
    if (this.albumsTimer) clearTimeout(this.albumsTimer);
    this.albumsTimer = null;
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
  }

  private onJob(library: string, job: Job): void {
    if (library !== this.libraryId) return;
    const wasActive = this.jobs.some((j) => j.id === job.id && isActive(j));
    this.jobs = upsertJob(this.jobs, job);
    if (!isActive(job)) this.cancelling.delete(job.id);
    const current = this.currentImport;
    if (current && (current.plan_job_id === job.id || current.copy_job_id === job.id)) void this.refreshImport();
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
      if (finished && library === this.libraryId) {
        this.folders = await this.api.folders(library);
        // Applying an export adds tags, albums and smart albums.
        await Promise.all([this.loadDuplicateSummary(), this.loadTags(), this.loadAlbums(), this.loadSmartAlbums()]);
      }
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 401)) this.error = this.describeError(err);
    }
  }

  // ----- job polling (fallback) ---------------------------------------------

  get activeJobs(): Job[] {
    return this.jobs.filter(isActive);
  }

  /** Jobs started here are followed by polling when no event stream is open. */
  private schedulePollWithoutEvents(): void {
    if (!this.events) this.schedulePoll();
  }

  /** Keeps job progress coming after a dialog started a job itself. */
  followJobs(): void {
    this.schedulePollWithoutEvents();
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
      this.jobs = mergeJobs(this.jobs, jobs);
      for (const id of [...this.cancelling]) {
        if (!jobs.some((j) => j.id === id && isActive(j))) this.cancelling.delete(id);
      }
      // Show new items and folders while the scan runs (onboarding promise) and once at the end.
      await Promise.all([this.reloadAssets(), this.loadTrees(), this.refreshImport()]);
      if (finished) {
        this.folders = await this.api.folders(library);
        await Promise.all([this.loadTags(), this.loadAlbums(), this.loadSmartAlbums()]);
      }
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 401)) this.error = this.describeError(err);
    }
    const importBusy = this.currentImport && ['planning', 'copying'].includes(this.currentImport.status);
    if ((this.jobs.some(isActive) || importBusy) && !this.events) this.schedulePoll();
  }
}

export const app = new AppState();
