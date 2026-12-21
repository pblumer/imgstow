import { describe, expect, it } from 'vitest';
import { API_HEADER, API_REVISION, Api, ApiError, REQUEST_HEADER, accessKeyFromHash, serverFits, isErrorBody, shareTokenFromHash, shareUrl } from './api';
import { eventsUrl, mergeJobs, previewUrl, thumbnailUrl, upsertJob } from './api';

type Call = { input: string; init: RequestInit | undefined };

function fakeFetch(status: number, body: unknown, calls: Call[]) {
  return async (input: string, init?: RequestInit) => {
    calls.push({ input, init });
    const text = body === undefined ? null : JSON.stringify(body);
    return new Response(status === 204 ? null : text, { status, headers: { 'Content-Type': 'application/json' } });
  };
}

describe('Api', () => {
  it('sends the custom header only on state-changing requests', async () => {
    const calls: Call[] = [];
    const api = new Api(fakeFetch(201, { id: 'x', name: 'n', created_at: 'now' }, calls));
    await api.createLibrary('Family');
    await api.libraries();
    const post = calls[0]!.init!.headers as Record<string, string>;
    const get = calls[1]!.init!.headers as Record<string, string>;
    expect(post[REQUEST_HEADER]).toBe('1');
    expect(get[REQUEST_HEADER]).toBeUndefined();
    expect(calls[0]!.init!.body).toBe(JSON.stringify({ name: 'Family' }));
    expect(calls[0]!.init!.credentials).toBe('same-origin');
  });

  it('turns error bodies into ApiError and reports lost sessions', async () => {
    let lost = 0;
    const api = new Api(fakeFetch(401, { error: { code: 'unauthenticated', message: 'sign in' } }, []));
    api.onUnauthenticated = () => lost++;
    await expect(api.libraries()).rejects.toMatchObject({ status: 401, code: 'unauthenticated' });
    expect(lost).toBe(1);
    // A wrong key at sign-in is not a lost session.
    await expect(api.signIn('wrong')).rejects.toBeInstanceOf(ApiError);
    expect(lost).toBe(1);
  });

  it('names the API it was built for and tells whether a server fits (ADR 0059)', async () => {
    const calls: Call[] = [];
    const api = new Api(fakeFetch(200, [], calls));
    await api.libraries();
    const headers = calls[0]!.init!.headers as Record<string, string>;
    expect(headers[API_HEADER]).toBe(`1.${API_REVISION}`);
    expect(serverFits({ api_versions: ['1'], api_revision: API_REVISION })).toBe(true);
    expect(serverFits({ api_versions: ['1'], api_revision: API_REVISION + 3 })).toBe(true);
    expect(serverFits({ api_versions: ['1'], api_revision: API_REVISION - 1 })).toBe(false);
    expect(serverFits({ api_versions: ['2'], api_revision: 9 })).toBe(false);
  });

  it('reports when the server is lost and when it answers again', async () => {
    const seen: boolean[] = [];
    let up = false;
    const api = new Api(async () => {
      if (!up) throw new TypeError('failed to fetch');
      return new Response('[]', { status: 200 });
    });
    api.onReachable = (reachable) => seen.push(reachable);
    await expect(api.libraries()).rejects.toMatchObject({ code: 'network' });
    up = true;
    await api.libraries();
    expect(seen).toEqual([false, true]);
  });

  it('reports unreachable services as network errors', async () => {
    const api = new Api(async () => {
      throw new TypeError('failed to fetch');
    });
    await expect(api.health()).rejects.toMatchObject({ status: 0, code: 'network' });
  });

  it('encodes cursors, positions, filters and ids', async () => {
    const calls: Call[] = [];
    const api = new Api(fakeFetch(200, { items: [], total: 0 }, calls));
    const all = { folder: null, kind: null, order: 'newest' as const };
    await api.assets('lib/1', all, { cursor: 'n|2024-01-01T00:00:00|abc' }, 50);
    expect(calls[0]!.input).toBe('/api/v1/libraries/lib%2F1/assets?limit=50&cursor=n%7C2024-01-01T00%3A00%3A00%7Cabc');
    const folder = { folder: { folder: 'r1', path: 'Noel/2024', recursive: true }, kind: null, order: 'newest' as const };
    await api.assets('l', folder, null, 10);
    expect(calls[1]!.input).toBe('/api/v1/libraries/l/assets?folder=r1&path=Noel%2F2024&recursive=true&limit=10');
    await api.assets('l', { folder: { folder: 'r1', path: '', recursive: false }, kind: 'videos', order: 'oldest' }, {
      day: '2024-03-01',
      offset: 7,
    });
    expect(calls[2]!.input).toBe(
      '/api/v1/libraries/l/assets?folder=r1&kind=videos&order=oldest&limit=200&day=2024-03-01&offset=7',
    );
    await api.timeline('l', all);
    expect(calls[3]!.input).toBe('/api/v1/libraries/l/timeline');
    await api.timeline('l', { ...all, kind: 'photos' });
    expect(calls[4]!.input).toBe('/api/v1/libraries/l/timeline?kind=photos');
    await api.timeline('l', { ...all, minRating: 3, favorite: true, flag: 'pick', tag: 'Reisen/Rom' });
    expect(calls[5]!.input).toBe('/api/v1/libraries/l/timeline?min_rating=3&favorite=true&flag=pick&tag=Reisen%2FRom');
    await api.changeAssets('l', { items: [{ id: 'a', revision: 2 }], rating: 4 });
    expect(calls[6]!.input).toBe('/api/v1/libraries/l/assets/changes');
    expect(calls[6]!.init?.method).toBe('POST');
    await api.timeline('l', { ...all, smartAlbum: 's1', trash: true });
    expect(calls[7]!.input).toBe('/api/v1/libraries/l/timeline?smart_album=s1&trash=true');
    await api.purge('l', ['a']);
    expect(calls[8]!.input).toBe('/api/v1/libraries/l/trash/purge');
    expect(calls[8]!.init?.body).toBe('{"ids":["a"]}');
    await api.importItems('i/1', 'copy', 7, 50);
    expect(calls[9]!.input).toBe('/api/v1/imports/i%2F1/items?action=copy&after=7&limit=50');
    await api.createImport('l', '/media/card', 'r1', 'year_month');
    expect(calls[10]!.init?.body).toBe('{"source":"/media/card","target_root_id":"r1","layout":"year_month"}');
    await api.duplicates('l', '11.abc', 20, true);
    expect(calls[11]!.input).toBe('/api/v1/libraries/l/duplicates?limit=20&cursor=11.abc&ignored=true');
    await api.resolveDuplicates('l', [{ sha256: 's', keep: 'a', trash: ['b'] }], false);
    expect(calls[12]!.input).toBe('/api/v1/libraries/l/duplicates/resolve');
    expect(calls[12]!.init?.body).toBe('{"decisions":[{"sha256":"s","keep":"a","trash":["b"]}],"merge":false}');
    await api.ignoreDuplicates('l', 's', true);
    expect(calls[13]!.init?.body).toBe('{"sha256":"s","ignored":true}');
    await api.createExport('l', '/media/out', true, true);
    expect(calls[14]!.input).toBe('/api/v1/libraries/l/exports');
    expect(calls[14]!.init?.body).toBe('{"parent":"/media/out","include_trashed":true,"include_originals":true}');
  });
});

describe('helpers', () => {
  it('reads the access key from the fragment', () => {
    expect(accessKeyFromHash('#key=abc123')).toBe('abc123');
    expect(accessKeyFromHash('#other=1&key=k')).toBe('k');
    expect(accessKeyFromHash('')).toBeNull();
    expect(accessKeyFromHash('#key=')).toBeNull();
  });

  it('recognises error bodies', () => {
    expect(isErrorBody({ error: { code: 'x', message: 'y' } })).toBe(true);
    expect(isErrorBody({ error: 'x' })).toBe(false);
    expect(isErrorBody(null)).toBe(false);
  });
});

describe('job events', () => {
  const job = (id: string, status: string) => ({ id, status }) as unknown as import('./api-types').Job;

  it('builds the events URL', () => {
    expect(eventsUrl('lib/1')).toBe('/api/v1/libraries/lib%2F1/events');
  });

  it('upserts jobs, newest first', () => {
    const list = [job('a', 'running'), job('b', 'succeeded')];
    expect(upsertJob(list, job('c', 'running')).map((j) => j.id)).toEqual(['c', 'a', 'b']);
    const updated = upsertJob(list, job('a', 'succeeded'));
    expect(updated.map((j) => [j.id, j.status])).toEqual([
      ['a', 'succeeded'],
      ['b', 'succeeded'],
    ]);
    expect(list[0]!.status).toBe('running');
  });

  it('keeps finished jobs finished when a fetched list is older', () => {
    const current = [job('b', 'succeeded'), job('a', 'running')];
    const fetched = [job('b', 'running'), job('a', 'succeeded'), job('c', 'failed')];
    expect(mergeJobs(current, fetched).map((j) => [j.id, j.status])).toEqual([
      ['b', 'succeeded'],
      ['a', 'succeeded'],
      ['c', 'failed'],
    ]);
  });

  it('keeps the final state when an older running snapshot arrives late', () => {
    // The start response (running) can arrive after the event of a job that
    // failed at once, e.g. a scan of an offline folder.
    const list = [job('a', 'failed')];
    expect(upsertJob(list, job('a', 'running'))[0]!.status).toBe('failed');
    expect(upsertJob(list, job('a', 'queued'))[0]!.status).toBe('failed');
  });
});

describe('picture URLs', () => {
  it('change with the edit and can ask for the original', () => {
    expect(thumbnailUrl('a1')).toBe('/api/v1/assets/a1/thumbnail');
    expect(thumbnailUrl('a1', null)).toBe('/api/v1/assets/a1/thumbnail');
    expect(thumbnailUrl('a1', 'v-3')).toBe('/api/v1/assets/a1/thumbnail?e=v-3');
    expect(previewUrl('a1', 'original')).toBe('/api/v1/assets/a1/preview?original=true');
  });
});

describe('share links', () => {
  it('read the token only from the fragment', () => {
    expect(shareTokenFromHash('#share=abc')).toBe('abc');
    expect(shareTokenFromHash('#key=abc')).toBeNull();
    expect(shareUrl('https://photos.example', 'abc')).toBe('https://photos.example/#share=abc');
  });
});
