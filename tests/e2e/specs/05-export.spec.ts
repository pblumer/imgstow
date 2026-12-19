// Metadata export (QA-04: export). The export folder is complete, its
// checksums match, and the library folders are refused as targets. Applying
// the export back restores marks and tags that were cleared, and a full export
// copies every original (LIB-04.4).
import { createHash } from 'node:crypto';
import { mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { setUpLibrary, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let before: Record<string, string>;
let exportFolder: string;

type Asset = { id: string; revision: number; rating: number; file_name: string; tags?: string[] };

async function api<T>(method: string, path: string, data?: unknown): Promise<T> {
  const response = await page.request.fetch(`${server.url}/api/v1${path}`, {
    method,
    data,
    headers: { 'x-imgstow-request': '1' },
  });
  expect(response.ok(), `${method} ${path}: ${response.status()}`).toBeTruthy();
  return (await response.json()) as T;
}

async function firstAsset(): Promise<{ library: string; asset: Asset }> {
  const [library] = await api<{ id: string }[]>('GET', '/libraries');
  const page = await api<{ items: Asset[] }>('GET', `/libraries/${library.id}/assets`);
  return { library: library.id, asset: page.items[0] };
}

async function mark(rating: number, tags: { add_tags?: string[]; remove_tags?: string[] }) {
  const { library, asset } = await firstAsset();
  await api('POST', `/libraries/${library}/assets/changes`, {
    items: [{ id: asset.id, revision: asset.revision }],
    rating,
    ...tags,
  });
  return asset.id;
}

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  before = snapshot(server.media);
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

const dialog = () => page.getByRole('dialog', { name: 'Export library metadata' });

test('a library folder is refused as target', async () => {
  await page.getByRole('button', { name: 'Export…' }).click();
  await dialog().locator('#export-parent').fill(join(server.media, 'Scans'));
  await dialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(dialog().getByRole('alert')).toBeVisible();
});

test('the export writes a complete, verifiable folder', async () => {
  await mark(5, { add_tags: ['Roundtrip'] });
  // The target must exist; the export creates its own folder inside.
  const parent = join(server.root, 'exports');
  mkdirSync(parent);
  await dialog().locator('#export-parent').fill(parent);
  await dialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(dialog().getByRole('status')).toContainText('8 media exported to', { timeout: 30_000 });

  const [folder] = readdirSync(parent);
  expect(folder).toMatch(/^imgstow-export-Family-/);
  const root = join(parent, folder);
  exportFolder = root;
  const manifest = JSON.parse(readFileSync(join(root, 'manifest.json'), 'utf8'));
  expect(manifest.format).toBe('imgstow.export');
  for (const file of manifest.files) {
    const sha = createHash('sha256').update(readFileSync(join(root, file.path))).digest('hex');
    expect(sha, file.path).toBe(file.sha256);
  }
  const lines = readFileSync(join(root, 'assets.jsonl'), 'utf8').trim().split('\n');
  expect(lines).toHaveLength(8);
  expect(manifest.files.filter((f: { path: string }) => f.path.endsWith('.xmp'))).toHaveLength(8);
});

test('originals are never changed', async () => {
  expect(snapshot(server.media)).toEqual(before);
});

test('applying the export restores cleared marks and tags', async () => {
  const id = await mark(0, { remove_tags: ['Roundtrip'] });
  await dialog().getByRole('button', { name: 'Apply an export…' }).click();
  const apply = page.getByRole('dialog', { name: 'Apply an export to this library' });
  await apply.locator('#apply-export-folder').fill(exportFolder);
  await apply.getByRole('button', { name: 'Show preview' }).click();
  const preview = apply.getByRole('region', { name: 'Preview' });
  await expect(preview).toContainText('8 of 8 media found in this library');
  await expect(preview).toContainText('1 medium gets new marks');
  await expect(preview).toContainText('1 tag added');
  await apply.getByRole('button', { name: 'Apply', exact: true }).click();
  await expect(apply.getByRole('status')).toContainText('Export applied', { timeout: 30_000 });
  const detail = await api<{ rating: number; tags: string[] }>('GET', `/assets/${id}`);
  expect(detail.rating).toBe(5);
  expect(detail.tags).toEqual(['Roundtrip']);
  await apply.getByRole('button', { name: 'Close' }).click();
});

test('a full export copies every original, verified by checksum', async () => {
  const parent = join(server.root, 'full');
  mkdirSync(parent);
  await page.getByRole('button', { name: 'Export…' }).click();
  await dialog().locator('#export-parent').fill(parent);
  await dialog().getByRole('checkbox', { name: /Include the originals/ }).check();
  await dialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(dialog().getByRole('status')).toContainText('8 media exported with their originals to', {
    timeout: 30_000,
  });
  const [folder] = readdirSync(parent);
  const root = join(parent, folder);
  const manifest = JSON.parse(readFileSync(join(root, 'manifest.json'), 'utf8'));
  expect(manifest.kind).toBe('full');
  const originals = manifest.files.filter((f: { path: string }) => f.path.startsWith('originals/'));
  expect(originals).toHaveLength(manifest.counts.originals);
  expect(manifest.counts.originals).toBeGreaterThanOrEqual(8);
  for (const file of originals) {
    const sha = createHash('sha256').update(readFileSync(join(root, file.path))).digest('hex');
    expect(sha, file.path).toBe(file.sha256);
  }
});

test('originals are still unchanged', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
