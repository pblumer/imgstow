// Metadata export (QA-04: export). The export folder is complete, its
// checksums match, and the library folders are refused as targets.
import { createHash } from 'node:crypto';
import { mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { setUpLibrary, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let before: Record<string, string>;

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
  // The target must exist; the export creates its own folder inside.
  const parent = join(server.root, 'exports');
  mkdirSync(parent);
  await dialog().locator('#export-parent').fill(parent);
  await dialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(dialog().getByRole('status')).toContainText('8 media exported to', { timeout: 30_000 });

  const [folder] = readdirSync(parent);
  expect(folder).toMatch(/^imgstow-export-Family-/);
  const root = join(parent, folder);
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
