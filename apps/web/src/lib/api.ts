// Thin client for /api/v1. All requests are same-origin; the session lives in an
// HttpOnly cookie the script never sees.
import type {
  CreatedShareLink,
  NewShareLink,
  ShareLink,
  SharedAlbum,
  SharedPage,
  NewAccount,
  SessionInfo,
  User,
  UserChanges,
  ApplyExportSummary,
  PhotoExportRequest,
  VideoExportRequest,
  VideoFormatOption,
  ApplyMode,
  Album,
  AlbumItemsResult,
  AlbumKind,
  AssetChangeRequest,
  AssetDetail,
  AssetPage,
  BatchUpdateResult,
  Facets,
  Flag,
  ErrorBody,
  FolderNode,
  Health,
  Import,
  ImportAction,
  ImportItem,
  ImportLayout,
  Job,
  JobItemIssue,
  KindFilter,
  Library,
  LibraryMember,
  MemberRequest,
  RuleMatch,
  SessionState,
  SmartAlbum,
  SmartRule,
  IntegrityReport,
  Upload,
  UploadedFile,
  MetricsReport,
  PurgePreview,
  ScanFilter,
  S3RootRequest,
  StorageRoot,
  Transfer,
  TransferRequest,
  OfflinePinRequest,
  OfflineStatus,
  RootUsage,
  StorageFilter,
  SystemInfo,
  TagCount,
  Timeline,
  TimelineOrder,
  TrashResult,
  DuplicateDecision,
  DuplicatePage,
  DuplicateResolution,
  DuplicateSummary,
  MapSettings,
  BackupReport,
  S3CredentialsRequest,
  MapTiles,
  MapView,
  SimilarLevel,
  SimilarPage,
  SimilarSummary,
  Export,
  EditRecipe,
  EditRevision,
  EditStep,
  EditVariant,
  EditPreset,
  PresetFile,
  PresetUpdate,
  VideoPreviewState,
} from './api-types';

export const API_BASE = '/api/v1';
/** Header every state-changing request must carry (see the server's request guard). */
export const REQUEST_HEADER = 'X-Imgstow-Request';
/** The API this page was built for, sent with every request (ADR 0059). The
 * revision grows with the server's `API_REVISION`. */
export const API_HEADER = 'X-Imgstow-Api';
export const API_MAJOR = '1';
export const API_REVISION = 1;

/** Whether a server offers what this page needs: its major version, and at
 * least its revision (revisions only add). */
export function serverFits(health: Pick<Health, 'api_versions' | 'api_revision'>): boolean {
  return health.api_versions.includes(API_MAJOR) && health.api_revision >= API_REVISION;
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

/** Restricts the timeline to one folder of a referenced folder (storage root). */
export interface AssetFilter {
  folder: string;
  /** Relative to the referenced folder; '' for its top level. */
  path: string;
  recursive: boolean;
}

/** What a timeline shows: folder (or the whole library), kind, order and marks. */
export interface TimelineQuery {
  /** Only media with a position in this area (`south,west,north,east`). */
  area?: string | null;
  /** Only media on this kind of storage, or with an offline copy (ADR 0050). */
  storage?: StorageFilter | null;
  folder: AssetFilter | null;
  kind: KindFilter | null;
  order: TimelineOrder;
  /** 0 = any rating. */
  minRating?: number;
  favorite?: boolean;
  flag?: Flag | null;
  tag?: string | null;
  album?: string | null;
  smartAlbum?: string | null;
  /** The trash instead of the library. */
  trash?: boolean;
  /** Text search: whitespace-separated terms, all must match. */
  search?: string | null;
}

/** Where a page starts: from the beginning, after a cursor, or at day + offset. */
export type PageAt = { cursor: string } | { day: string; offset: number } | null;

function timelineParams(query: TimelineQuery): URLSearchParams {
  const params = new URLSearchParams();
  if (query.folder) {
    params.set('folder', query.folder.folder);
    if (query.folder.path) params.set('path', query.folder.path);
    if (query.folder.recursive) params.set('recursive', 'true');
  }
  if (query.kind) params.set('kind', query.kind);
  if (query.order !== 'newest') params.set('order', query.order);
  if (query.minRating) params.set('min_rating', String(query.minRating));
  if (query.favorite) params.set('favorite', 'true');
  if (query.flag) params.set('flag', query.flag);
  if (query.tag) params.set('tag', query.tag);
  if (query.album) params.set('album', query.album);
  if (query.smartAlbum) params.set('smart_album', query.smartAlbum);
  if (query.trash) params.set('trash', 'true');
  if (query.search?.trim()) params.set('q', query.search.trim());
  if (query.area) params.set('area', query.area);
  if (query.storage) params.set('storage', query.storage);
  return params;
}

export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

export function isErrorBody(value: unknown): value is ErrorBody {
  if (typeof value !== 'object' || value === null) return false;
  const error = (value as { error?: unknown }).error;
  return (
    typeof error === 'object' &&
    error !== null &&
    typeof (error as { code?: unknown }).code === 'string' &&
    typeof (error as { message?: unknown }).message === 'string'
  );
}

export class Api {
  /** Called when the server answers 401 to a request that needed a session. */
  onUnauthenticated: () => void = () => {};
  /** Called with false when a request finds no server, and with true when
   * one answers again. */
  onReachable: (reachable: boolean) => void = () => {};

  constructor(private readonly fetcher: Fetch = (input, init) => fetch(input, init)) {}

  private async request<T>(
    method: string,
    path: string,
    body?: unknown,
    raw?: { body: Blob; signal?: AbortSignal },
  ): Promise<T> {
    const headers: Record<string, string> = {
      Accept: 'application/json',
      [API_HEADER]: `${API_MAJOR}.${API_REVISION}`,
    };
    if (method !== 'GET') headers[REQUEST_HEADER] = '1';
    if (raw) headers['Content-Type'] = 'application/octet-stream';
    else if (body !== undefined) headers['Content-Type'] = 'application/json';
    let response: Response;
    try {
      response = await this.fetcher(API_BASE + path, {
        method,
        headers,
        credentials: 'same-origin',
        body: raw ? raw.body : body === undefined ? undefined : JSON.stringify(body),
        signal: raw?.signal,
      });
    } catch (err) {
      if (raw?.signal?.aborted) throw err;
      this.onReachable(false);
      throw new ApiError(0, 'network', 'the imgstow service cannot be reached');
    }
    this.onReachable(true);
    if (response.status === 204) return undefined as T;
    let payload: unknown;
    try {
      payload = await response.json();
    } catch {
      payload = null;
    }
    if (!response.ok) {
      // Share links (ADR 0057) and the sign-in routes answer for themselves.
      const own = path === '/session' || path === '/setup' || path.startsWith('/shared/');
      if (response.status === 401 && !own) this.onUnauthenticated();
      if (isErrorBody(payload)) {
        throw new ApiError(response.status, payload.error.code, payload.error.message);
      }
      throw new ApiError(response.status, 'http', `request failed with status ${response.status}`);
    }
    return payload as T;
  }

  health(): Promise<Health> {
    return this.request('GET', '/health');
  }
  session(): Promise<SessionState> {
    return this.request('GET', '/session');
  }
  signIn(accessKey: string): Promise<void> {
    return this.request('POST', '/session', { access_key: accessKey });
  }
  signInAccount(username: string, password: string): Promise<void> {
    return this.request('POST', '/session', { username, password });
  }
  setUp(setupToken: string, username: string, displayName: string, password: string): Promise<User> {
    return this.request('POST', '/setup', {
      setup_token: setupToken,
      username,
      display_name: displayName,
      password,
    });
  }
  account(): Promise<User> {
    return this.request('GET', '/account');
  }
  changePassword(currentPassword: string, newPassword: string): Promise<void> {
    return this.request('PUT', '/account/password', {
      current_password: currentPassword,
      new_password: newPassword,
    });
  }
  accountSessions(): Promise<SessionInfo[]> {
    return this.request('GET', '/account/sessions');
  }
  revokeSession(id: string): Promise<void> {
    return this.request('DELETE', `/account/sessions/${encodeURIComponent(id)}`);
  }
  users(): Promise<User[]> {
    return this.request('GET', '/users');
  }
  createUser(account: NewAccount): Promise<User> {
    return this.request('POST', '/users', account);
  }
  updateUser(id: string, changes: UserChanges): Promise<User> {
    return this.request('PATCH', `/users/${encodeURIComponent(id)}`, changes);
  }
  resetPassword(id: string, newPassword: string): Promise<void> {
    return this.request('PUT', `/users/${encodeURIComponent(id)}/password`, { new_password: newPassword });
  }
  shareLinks(album: string): Promise<ShareLink[]> {
    return this.request('GET', `/albums/${encodeURIComponent(album)}/share-links`);
  }
  createShareLink(album: string, link: NewShareLink): Promise<CreatedShareLink> {
    return this.request('POST', `/albums/${encodeURIComponent(album)}/share-links`, link);
  }
  revokeShareLink(id: string): Promise<ShareLink> {
    return this.request('DELETE', `/share-links/${encodeURIComponent(id)}`);
  }
  /** A visitor opens a link; the server sets a cookie for the shared routes. */
  openShare(token: string): Promise<SharedAlbum> {
    return this.request('POST', '/shared/session', { token });
  }
  closeShare(): Promise<void> {
    return this.request('DELETE', '/shared/session');
  }
  sharedAlbum(): Promise<SharedAlbum> {
    return this.request('GET', '/shared/album');
  }
  sharedItems(cursor?: string | null): Promise<SharedPage> {
    const query = cursor ? `?cursor=${encodeURIComponent(cursor)}` : '';
    return this.request('GET', `/shared/items${query}`);
  }
  sharedVideo(asset: string, start: boolean): Promise<VideoPreviewState> {
    return this.request(start ? 'POST' : 'GET', `/shared/assets/${encodeURIComponent(asset)}/video-preview`);
  }
  members(library: string): Promise<LibraryMember[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/members`);
  }
  setMember(library: string, member: MemberRequest): Promise<LibraryMember> {
    return this.request('PUT', `/libraries/${encodeURIComponent(library)}/members`, member);
  }
  removeMember(library: string, user: string): Promise<void> {
    return this.request('DELETE', `/libraries/${encodeURIComponent(library)}/members/${encodeURIComponent(user)}`);
  }
  revokeUserSessions(id: string): Promise<void> {
    return this.request('DELETE', `/users/${encodeURIComponent(id)}/sessions`);
  }
  signOut(): Promise<void> {
    return this.request('DELETE', '/session');
  }
  system(): Promise<SystemInfo> {
    return this.request('GET', '/system');
  }
  metrics(): Promise<MetricsReport> {
    return this.request('GET', '/system/metrics');
  }
  startIntegrityCheck(library: string, verifyContent: boolean): Promise<Job> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/integrity-checks`, {
      verify_content: verifyContent,
    });
  }
  integrityReport(job: string, limit = 200): Promise<IntegrityReport> {
    return this.request('GET', `/jobs/${encodeURIComponent(job)}/integrity-report?limit=${limit}`);
  }
  libraries(): Promise<Library[]> {
    return this.request('GET', '/libraries');
  }
  changeAssets(library: string, change: AssetChangeRequest): Promise<BatchUpdateResult> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/assets/changes`, change);
  }
  albums(library: string): Promise<Album[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/albums`);
  }
  createAlbum(library: string, name: string, kind: AlbumKind, parentId: string | null): Promise<Album> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/albums`, {
      name,
      kind,
      ...(parentId ? { parent_id: parentId } : {}),
    });
  }
  /**
   * `parentId`: undefined keeps the place, null moves to the top level.
   * `coverId`: undefined keeps the cover, null returns to the first medium.
   */
  updateAlbum(
    id: string,
    revision: number,
    name?: string,
    parentId?: string | null,
    coverId?: string | null,
  ): Promise<Album> {
    return this.request('PATCH', `/albums/${encodeURIComponent(id)}`, {
      revision,
      ...(name !== undefined ? { name } : {}),
      ...(parentId !== undefined ? { parent_id: parentId } : {}),
      ...(coverId !== undefined ? { cover_id: coverId } : {}),
    });
  }
  /** Moves media before `before` in the album's manual order (at the end when null). */
  reorderAlbum(id: string, revision: number, items: string[], before: string | null): Promise<Album> {
    return this.request('POST', `/albums/${encodeURIComponent(id)}/order`, {
      revision,
      items,
      ...(before ? { before } : {}),
    });
  }
  deleteAlbum(id: string, revision: number): Promise<void> {
    return this.request('DELETE', `/albums/${encodeURIComponent(id)}?revision=${revision}`);
  }
  changeAlbumItems(id: string, add: string[], remove: string[]): Promise<AlbumItemsResult> {
    return this.request('POST', `/albums/${encodeURIComponent(id)}/items`, { add, remove });
  }
  trash(library: string, ids: string[]): Promise<TrashResult> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/trash`, { ids });
  }
  restore(library: string, ids: string[]): Promise<TrashResult> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/trash/restore`, { ids });
  }
  purge(library: string, ids: string[], deleteFiles = false): Promise<TrashResult> {
    const body = deleteFiles ? { ids, delete_files: true } : { ids };
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/trash/purge`, body);
  }
  emptyTrash(library: string, deleteFiles = false): Promise<TrashResult> {
    const query = deleteFiles ? '?delete_files=true' : '';
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/trash/empty${query}`);
  }
  /** What removing these media (null: the whole trash) would do to files. */
  purgePreview(library: string, ids: string[] | null): Promise<PurgePreview> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/trash/purge-preview`, { ids });
  }
  exports(library: string): Promise<Export[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/exports`);
  }
  /** Starts a metadata export into a new folder inside `parent`. */
  createExport(library: string, parent: string, includeTrashed: boolean, includeOriginals = false): Promise<Export> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/exports`, {
      parent,
      include_trashed: includeTrashed,
      include_originals: includeOriginals,
    });
  }
  /** Renders photos with their edits into a new folder (EDIT-01); a job. */
  createPhotoExport(library: string, request: PhotoExportRequest): Promise<Export> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/photo-exports`, request);
  }
  /** Converts videos with their edits into a new folder (VID-01.2); a job. */
  createVideoExport(library: string, request: VideoExportRequest): Promise<Export> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/video-exports`, request);
  }
  /** Video export formats and whether the installed FFmpeg can make them. */
  videoFormats(): Promise<VideoFormatOption[]> {
    return this.request('GET', '/video-formats');
  }
  getExport(id: string): Promise<Export> {
    return this.request('GET', `/exports/${encodeURIComponent(id)}`);
  }
  /** What applying the export in `folder` would change; changes nothing. */
  previewApplyExport(library: string, folder: string, mode: ApplyMode): Promise<ApplyExportSummary> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/export-applications/preview`, { folder, mode });
  }
  /** Applies exactly the previewed export (by its manifest checksum) as a job. */
  applyExport(library: string, folder: string, mode: ApplyMode, manifestSha256: string): Promise<Job> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/export-applications`, {
      folder,
      mode,
      manifest_sha256: manifestSha256,
    });
  }
  duplicateSummary(library: string): Promise<DuplicateSummary> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/duplicates/summary`);
  }
  /** Groups of identical media, largest files first. */
  duplicates(library: string, cursor: string | null, limit: number, ignored = false): Promise<DuplicatePage> {
    const params = new URLSearchParams({ limit: String(limit) });
    if (cursor) params.set('cursor', cursor);
    if (ignored) params.set('ignored', 'true');
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/duplicates?${params}`);
  }
  resolveDuplicates(library: string, decisions: DuplicateDecision[], merge: boolean): Promise<DuplicateResolution> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/duplicates/resolve`, { decisions, merge });
  }
  ignoreDuplicates(library: string, sha256: string, ignored: boolean): Promise<void> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/duplicates/ignore`, { sha256, ignored });
  }
  /** Media with a position in the visible `view`, grouped for `zoom`. */
  map(library: string, query: TimelineQuery, view: string, zoom: number): Promise<MapView> {
    const params = timelineParams({ ...query, area: null });
    params.set('view', view);
    params.set('zoom', String(zoom));
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/map?${params}`);
  }
  mapSettings(): Promise<MapSettings> {
    return this.request('GET', '/settings/map');
  }
  setMapTiles(tiles: MapTiles): Promise<MapSettings> {
    return this.request('PUT', '/settings/map', tiles);
  }
  /** Writes a backup of the catalog into a new folder below `target` (ADR 0061). */
  createBackup(target: string): Promise<BackupReport> {
    return this.request('POST', '/backups', { target });
  }
  /** Enters the credentials of an S3 storage again, e.g. after a restore (ADR 0061). */
  setS3Credentials(folder: string, credentials: S3CredentialsRequest): Promise<StorageRoot> {
    return this.request('PUT', `/folders/${encodeURIComponent(folder)}/s3-credentials`, credentials);
  }
  similarSummary(library: string, level: SimilarLevel): Promise<SimilarSummary> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/similar/summary?level=${level}`);
  }
  /** Groups of similar photos, newest first. */
  similar(library: string, level: SimilarLevel, cursor: string | null, limit: number, ignored = false): Promise<SimilarPage> {
    const params = new URLSearchParams({ level, limit: String(limit) });
    if (cursor) params.set('cursor', cursor);
    if (ignored) params.set('ignored', 'true');
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/similar?${params}`);
  }
  ignoreSimilar(library: string, contents: string[], ignored: boolean): Promise<void> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/similar/ignore`, { contents, ignored });
  }
  setTrashRetention(library: string, days: number): Promise<Library> {
    return this.request('PATCH', `/libraries/${encodeURIComponent(library)}`, { trash_retention_days: days });
  }
  smartAlbums(library: string): Promise<SmartAlbum[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/smart-albums`);
  }
  createSmartAlbum(library: string, name: string, rule: SmartRule): Promise<SmartAlbum> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/smart-albums`, { name, rule });
  }
  /** Omitted `name` or `rule` stay as they are. */
  updateSmartAlbum(id: string, revision: number, name?: string, rule?: SmartRule): Promise<SmartAlbum> {
    return this.request('PATCH', `/smart-albums/${encodeURIComponent(id)}`, {
      revision,
      ...(name !== undefined ? { name } : {}),
      ...(rule !== undefined ? { rule } : {}),
    });
  }
  deleteSmartAlbum(id: string, revision: number): Promise<void> {
    return this.request('DELETE', `/smart-albums/${encodeURIComponent(id)}?revision=${revision}`);
  }
  previewRule(library: string, rule: SmartRule): Promise<RuleMatch> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/smart-albums/preview`, rule);
  }
  facets(library: string): Promise<Facets> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/facets`);
  }
  tags(library: string): Promise<TagCount[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/tags`);
  }
  createLibrary(name: string): Promise<Library> {
    return this.request('POST', '/libraries', { name });
  }
  folders(library: string): Promise<StorageRoot[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/folders`);
  }
  addFolder(library: string, path: string): Promise<StorageRoot> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/folders`, { path });
  }
  /** Catalogs a bucket or prefix of S3 storage read-only (ADR 0047). */
  addS3Root(library: string, request: S3RootRequest): Promise<StorageRoot> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/s3-roots`, request);
  }
  /** Managed storage in the storage the operator provides (ADR 0065). */
  addProvidedStorage(library: string, displayName: string | null): Promise<StorageRoot> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/provided-storage`, {
      display_name: displayName,
    });
  }
  addManagedFolder(library: string, path: string): Promise<StorageRoot> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/managed-folders`, { path });
  }
  imports(library: string): Promise<Import[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/imports`);
  }
  createUpload(library: string, target: string): Promise<Upload> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/uploads`, { target_root_id: target });
  }
  /** Sends one file; its bytes are streamed as the request body. */
  editVariants(asset: string): Promise<EditVariant[]> {
    return this.request('GET', `/assets/${encodeURIComponent(asset)}/edits`);
  }
  createEditVariant(asset: string, name: string, recipe?: EditRecipe): Promise<EditVariant> {
    return this.request('POST', `/assets/${encodeURIComponent(asset)}/edits`, recipe ? { name, recipe } : { name });
  }
  saveEdit(variant: string, revision: number, recipe: EditRecipe): Promise<EditVariant> {
    return this.request('PUT', `/edits/${encodeURIComponent(variant)}/recipe`, { revision, recipe });
  }
  stepEdit(variant: string, revision: number, step: EditStep): Promise<EditVariant> {
    return this.request('POST', `/edits/${encodeURIComponent(variant)}/steps`, { revision, step });
  }
  renameEditVariant(variant: string, revision: number, name: string): Promise<EditVariant> {
    return this.request('PATCH', `/edits/${encodeURIComponent(variant)}`, { revision, name });
  }
  deleteEditVariant(variant: string, revision: number): Promise<void> {
    return this.request('DELETE', `/edits/${encodeURIComponent(variant)}?revision=${revision}`);
  }
  editHistory(variant: string): Promise<EditRevision[]> {
    return this.request('GET', `/edits/${encodeURIComponent(variant)}/history`);
  }
  editPresets(): Promise<EditPreset[]> {
    return this.request('GET', '/edit-presets');
  }
  createEditPreset(name: string, recipe: EditRecipe): Promise<EditPreset> {
    return this.request('POST', '/edit-presets', { name, recipe });
  }
  updateEditPreset(id: string, update: PresetUpdate): Promise<EditPreset> {
    return this.request('PATCH', `/edit-presets/${encodeURIComponent(id)}`, update);
  }
  deleteEditPreset(id: string, revision: number): Promise<void> {
    return this.request('DELETE', `/edit-presets/${encodeURIComponent(id)}?revision=${revision}`);
  }
  /** The preset as a file to share. */
  exportEditPreset(id: string): Promise<PresetFile> {
    return this.request('GET', `/edit-presets/${encodeURIComponent(id)}/file`);
  }
  importEditPreset(file: unknown): Promise<EditPreset> {
    return this.request('POST', '/edit-presets/import', file);
  }
  applyEditPreset(library: string, preset: string, assets: string[], variantName: string): Promise<Job> {
    return this.request(
      'POST',
      `/libraries/${encodeURIComponent(library)}/edit-presets/${encodeURIComponent(preset)}/apply`,
      { assets, variant_name: variantName },
    );
  }
  /** The photo with a recipe applied, as a JPEG; abort it when a newer one is wanted. */
  async editPreview(asset: string, recipe: EditRecipe, maxEdge: number, signal?: AbortSignal): Promise<Blob> {
    let response: Response;
    try {
      response = await this.fetcher(`${API_BASE}/assets/${encodeURIComponent(asset)}/edit-preview`, {
        method: 'POST',
        headers: {
          Accept: 'image/jpeg',
          'Content-Type': 'application/json',
          [REQUEST_HEADER]: '1',
          [API_HEADER]: `${API_MAJOR}.${API_REVISION}`,
        },
        credentials: 'same-origin',
        body: JSON.stringify({ recipe, max_edge: maxEdge }),
        signal,
      });
    } catch (err) {
      if (signal?.aborted) throw err;
      throw new ApiError(0, 'network', 'the imgstow service cannot be reached');
    }
    if (!response.ok) {
      if (response.status === 401) this.onUnauthenticated();
      let payload: unknown = null;
      try {
        payload = await response.json();
      } catch {
        // not JSON
      }
      if (isErrorBody(payload)) throw new ApiError(response.status, payload.error.code, payload.error.message);
      throw new ApiError(response.status, 'http', `request failed with status ${response.status}`);
    }
    return response.blob();
  }
  uploadFile(upload: string, file: Blob, name: string, signal?: AbortSignal): Promise<UploadedFile> {
    const path = `/uploads/${encodeURIComponent(upload)}/files/${encodeURIComponent(name)}`;
    return this.request('PUT', path, undefined, { body: file, signal });
  }
  importUpload(upload: string, layout: ImportLayout): Promise<Import> {
    return this.request('POST', `/uploads/${encodeURIComponent(upload)}/import`, { layout });
  }
  discardUpload(upload: string): Promise<void> {
    return this.request('DELETE', `/uploads/${encodeURIComponent(upload)}`);
  }
  createImport(library: string, source: string, target: string, layout: ImportLayout): Promise<Import> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/imports`, {
      source,
      target_root_id: target,
      layout,
    });
  }
  getImport(id: string): Promise<Import> {
    return this.request('GET', `/imports/${encodeURIComponent(id)}`);
  }
  importItems(id: string, action: ImportAction | null, after: number | null, limit = 100): Promise<ImportItem[]> {
    const params = new URLSearchParams();
    if (action) params.set('action', action);
    if (after !== null) params.set('after', String(after));
    params.set('limit', String(limit));
    return this.request('GET', `/imports/${encodeURIComponent(id)}/items?${params}`);
  }
  startImport(id: string): Promise<Import> {
    return this.request('POST', `/imports/${encodeURIComponent(id)}/start`);
  }
  discardImport(id: string): Promise<Import> {
    return this.request('POST', `/imports/${encodeURIComponent(id)}/discard`);
  }
  /** Plans copying or moving media to other storage (ADR 0049). */
  createTransfer(library: string, request: TransferRequest): Promise<Transfer> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/transfers`, request);
  }
  getTransfer(id: string): Promise<Transfer> {
    return this.request('GET', `/transfers/${encodeURIComponent(id)}`);
  }
  startTransfer(id: string): Promise<Transfer> {
    return this.request('POST', `/transfers/${encodeURIComponent(id)}/start`);
  }
  discardTransfer(id: string): Promise<Transfer> {
    return this.request('POST', `/transfers/${encodeURIComponent(id)}/discard`);
  }
  /** What is kept offline in a library (ADR 0050). */
  offlineStatus(library: string): Promise<OfflineStatus> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/offline`);
  }
  pinOffline(library: string, request: OfflinePinRequest): Promise<OfflineStatus> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/offline/pins`, request);
  }
  syncOffline(library: string): Promise<OfflineStatus> {
    return this.request('POST', `/libraries/${encodeURIComponent(library)}/offline/sync`);
  }
  /** Requests and bytes measured per bucket since the start. */
  storageUsage(library: string): Promise<RootUsage[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/storage-usage`);
  }
  startScan(folder: string): Promise<Job> {
    return this.request('POST', `/folders/${encodeURIComponent(folder)}/scans`);
  }
  jobs(library: string, limit = 20): Promise<Job[]> {
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/jobs?limit=${limit}`);
  }
  job(id: string): Promise<Job> {
    return this.request('GET', `/jobs/${encodeURIComponent(id)}`);
  }
  cancelJob(id: string): Promise<Job> {
    return this.request('POST', `/jobs/${encodeURIComponent(id)}/cancel`);
  }
  pauseJob(id: string): Promise<Job> {
    return this.request('POST', `/jobs/${encodeURIComponent(id)}/pause`);
  }
  resumeJob(id: string): Promise<Job> {
    return this.request('POST', `/jobs/${encodeURIComponent(id)}/resume`);
  }
  setAutoScan(folder: string, minutes: number | null): Promise<StorageRoot> {
    return this.request('PUT', `/folders/${encodeURIComponent(folder)}/auto-scan`, { minutes });
  }
  setScanFilter(folder: string, filter: ScanFilter): Promise<StorageRoot> {
    return this.request('PUT', `/folders/${encodeURIComponent(folder)}/scan-filter`, filter);
  }
  jobIssues(id: string, limit = 200): Promise<JobItemIssue[]> {
    return this.request('GET', `/jobs/${encodeURIComponent(id)}/issues?limit=${limit}`);
  }
  folderTree(folder: string): Promise<FolderNode[]> {
    return this.request('GET', `/folders/${encodeURIComponent(folder)}/tree`);
  }
  assets(library: string, query: TimelineQuery, at: PageAt, limit = 200): Promise<AssetPage> {
    const params = timelineParams(query);
    params.set('limit', String(limit));
    if (at && 'cursor' in at) params.set('cursor', at.cursor);
    if (at && 'day' in at) {
      params.set('day', at.day);
      if (at.offset) params.set('offset', String(at.offset));
    }
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/assets?${params}`);
  }
  timeline(library: string, query: TimelineQuery): Promise<Timeline> {
    const params = timelineParams(query).toString();
    return this.request('GET', `/libraries/${encodeURIComponent(library)}/timeline${params ? `?${params}` : ''}`);
  }
  asset(id: string): Promise<AssetDetail> {
    return this.request('GET', `/assets/${encodeURIComponent(id)}`);
  }
  /** State of a video's converted preview (ADR 0042). */
  videoPreview(id: string): Promise<VideoPreviewState> {
    return this.request('GET', `/assets/${encodeURIComponent(id)}/video-preview`);
  }
  /** Starts converting a video's preview; `retry` after a failure. */
  startVideoPreview(id: string, retry = false): Promise<VideoPreviewState> {
    return this.request('POST', `/assets/${encodeURIComponent(id)}/video-preview${retry ? '?retry=true' : ''}`);
  }
  cancelVideoPreview(id: string): Promise<VideoPreviewState> {
    return this.request('DELETE', `/assets/${encodeURIComponent(id)}/video-preview`);
  }
}

/** Server-sent events of a library (`job`, `resync`); see the OpenAPI document. */
export function eventsUrl(library: string): string {
  return `${API_BASE}/libraries/${encodeURIComponent(library)}/events`;
}

/** Applies a job update to a list (newest first), replacing an older state. */
/**
 * Takes a fetched job list, but keeps the final state of jobs that finished
 * while the list was on its way (the fetched copy is an older snapshot).
 */
export function mergeJobs(current: readonly Job[], fetched: readonly Job[]): Job[] {
  return fetched.map((job) => {
    const known = current.find((j) => j.id === job.id);
    return known && !isActive(known) && isActive(job) ? known : job;
  });
}

export function upsertJob(jobs: readonly Job[], job: Job): Job[] {
  const index = jobs.findIndex((j) => j.id === job.id);
  if (index < 0) return [job, ...jobs];
  // A finished job never runs again: an older "running" snapshot (e.g. the
  // response to the start request arriving after the job's final event) must
  // not replace the final state.
  if (!isActive(jobs[index]!) && isActive(job)) return [...jobs];
  const next = [...jobs];
  next[index] = job;
  return next;
}

/**
 * The viewer's preview. An edited photo is shown with its edit; pass the
 * asset's `edit` token so the URL changes with the edit (ADR 0036), or
 * `'original'` for the unedited picture.
 */
export function previewUrl(asset: string, edit?: string | null): string {
  return `${API_BASE}/assets/${encodeURIComponent(asset)}/preview${derivativeQuery(edit)}`;
}

function derivativeQuery(edit: string | null | undefined): string {
  if (edit === 'original') return '?original=true';
  return edit ? `?e=${encodeURIComponent(edit)}` : '';
}
export function videoUrl(asset: string): string {
  return `${API_BASE}/assets/${encodeURIComponent(asset)}/video`;
}
/** The short video inside a Motion Photo (ADR 0045). */
export function motionVideoUrl(asset: string): string {
  return `${API_BASE}/assets/${encodeURIComponent(asset)}/motion-video`;
}
/** The converted preview of a video, once it is ready. */
export function videoPreviewUrl(asset: string): string {
  return `${API_BASE}/assets/${encodeURIComponent(asset)}/video-preview/file`;
}
/** Grid thumbnail; `edit` as for {@link previewUrl}. */
export function thumbnailUrl(asset: string, edit?: string | null): string {
  return `${API_BASE}/assets/${encodeURIComponent(asset)}/thumbnail${derivativeQuery(edit)}`;
}

export function isActive(job: Job): boolean {
  return job.status === 'queued' || job.status === 'running';
}

/**
 * Reads the access key from a `#key=...` fragment (the sign-in link printed by
 * the server or opened by the desktop host).
 */
export function accessKeyFromHash(hash: string): string | null {
  return fromHash(hash, 'key');
}

/** The one-time setup token of a new server, from the setup link (`#setup=`). */
export function setupTokenFromHash(hash: string): string | null {
  return fromHash(hash, 'setup');
}

/** The token of a share link (`/#share=<token>`, ADR 0057). */
export function shareTokenFromHash(hash: string): string | null {
  return fromHash(hash, 'share');
}

/** URL of a shared medium's picture: `thumbnail`, `preview` or `download`. */
export function sharedPictureUrl(asset: string, kind: 'thumbnail' | 'preview' | 'download', edit?: string | null): string {
  return `${API_BASE}/shared/assets/${encodeURIComponent(asset)}/${kind}${derivativeQuery(edit)}`;
}

export function sharedVideoUrl(asset: string): string {
  return `${API_BASE}/shared/assets/${encodeURIComponent(asset)}/video-preview/file`;
}

/** The address a share link opens: the token only in the fragment. */
export function shareUrl(origin: string, token: string): string {
  return `${origin}/#share=${token}`;
}

function fromHash(hash: string, name: string): string | null {
  const params = new URLSearchParams(hash.startsWith('#') ? hash.slice(1) : hash);
  const value = params.get(name);
  return value && value.trim().length > 0 ? value.trim() : null;
}
