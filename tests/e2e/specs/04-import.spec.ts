// Import from a memory card into a managed folder (QA-04: import). Duplicates
// already in the library are skipped; the source is only read.
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let card: Record<string, string>;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  card = snapshot(server.card);
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

test('the managed folder is set up once', async () => {
  await page.getByRole('button', { name: 'Import…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#managed-folder').fill(join(server.root, 'Library'));
  await dialog.getByRole('button', { name: 'Set up folder' }).click();
  await expect(dialog.locator('#import-source')).toBeVisible();
});

test('the preview shows what is new and what is already there', async () => {
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#import-source').fill(server.card);
  await dialog.getByRole('button', { name: 'Prepare preview' }).click();
  // Two of the three card files are already in the library.
  await expect(dialog.getByRole('button', { name: 'Import 1 file' })).toBeVisible({ timeout: 30_000 });
});

test('the import copies, verifies and catalogs the new file', async () => {
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.getByRole('button', { name: 'Import 1 file' }).click();
  await expect(dialog).toContainText('1 file was imported.', { timeout: 30_000 });
  await expect(dialog).toContainText('2 were already in the library.');
  await dialog.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('9 items');
  expect(existsSync(join(server.root, 'Library'))).toBe(true);
});

test('the memory card is only read', async () => {
  expect(snapshot(server.card)).toEqual(card);
});
