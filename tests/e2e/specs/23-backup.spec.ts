// Guided backup (OPS-01.1, ADR 0061): the administrator backs up the catalog
// from the settings into a folder the server may use; the folder holds the
// snapshot and a manifest whose SHA-256 matches. A folder outside the
// server's folders is refused. Restoring is covered by the server's tests.
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

async function backupSection() {
  await page.getByRole('button', { name: 'Settings' }).click();
  const settings = page.getByRole('dialog', { name: 'Settings' });
  const field = settings.getByLabel('Folder for the backup');
  if (!(await field.isVisible())) await settings.getByText('Backup', { exact: true }).click();
  await expect(field).toBeVisible();
  return settings;
}

test('a folder outside the server folders is refused', async () => {
  const settings = await backupSection();
  await settings.getByLabel('Folder for the backup').fill('/');
  await settings.getByRole('button', { name: 'Back up now' }).click();
  await expect(settings.getByRole('alert')).toBeVisible();
  await page.keyboard.press('Escape');
});

test('the administrator backs up the catalog', async () => {
  const target = join(server.root, 'backups');
  mkdirSync(target);
  const settings = await backupSection();
  await expect(settings.getByText(/three copies on two kinds of storage/)).toBeVisible();
  await settings.getByLabel('Folder for the backup').fill(target);
  await settings.getByRole('button', { name: 'Back up now' }).click();
  await expect(settings.getByText('Backup written and checked:')).toBeVisible();

  const [folder] = readdirSync(target);
  expect(folder).toMatch(/^imgstow-backup-\d{8}-\d{6}$/);
  await expect(settings.getByText(folder!)).toBeVisible();
  const manifest = JSON.parse(readFileSync(join(target, folder!, 'manifest.json'), 'utf8'));
  const snapshot = readFileSync(join(target, folder!, manifest.catalog.name));
  expect(createHash('sha256').update(snapshot).digest('hex')).toBe(manifest.catalog.sha256);
  expect(manifest.tables.assets).toBe(8);
  await expect(settings.getByText(manifest.catalog.sha256)).toBeVisible();
});
