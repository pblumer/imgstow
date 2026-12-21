// Rights and an offline folder (QA-04: Rechte, offline). Without the setup
// token nobody becomes administrator; folders outside the allowed media root are refused;
// a folder that disappears is shown as offline and nothing is lost.
import { copyFileSync, renameSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await browser.newPage();
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

test('without the setup token nobody becomes administrator', async () => {
  await page.goto(server.url);
  await expect(page.getByRole('heading', { name: 'Set up imgstow' })).toBeVisible();
  await page.getByLabel('Setup token').fill('not-the-token-not-the-token-not-the-token');
  await page.getByLabel('Your name').fill('Eve');
  await page.getByLabel('User name').fill('eve');
  await page.getByLabel('Password', { exact: true }).fill('eve tries her luck');
  await page.getByLabel('Repeat the password').fill('eve tries her luck');
  await page.getByRole('button', { name: 'Create administrator' }).click();
  await expect(page.getByRole('alert')).toContainText('This setup token is not valid.');
  const api = await page.request.get(`${server.url}/api/v1/libraries`);
  expect(api.status()).toBe(401);
});

test('a folder outside the allowed media root is refused', async () => {
  await setUpLibrary(page, server);
  await page.getByRole('button', { name: 'Add folder' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add folder' });
  await dialog.locator('#add-folder-path').fill(dirname(server.root));
  await dialog.getByRole('button', { name: 'Add and scan' }).click();
  await expect(dialog.getByRole('alert')).toBeVisible();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});

test('a folder that disappears is offline and comes back intact', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  const away = join(server.root, 'media-unplugged');
  renameSync(server.media, away);
  await nav.getByRole('button', { name: 'Scan media again' }).click();
  await expect(nav).toContainText('offline', { timeout: 30_000 });
  // Nothing is removed from the catalog while the drive is away.
  await expect(count(page)).toHaveText('8 items');

  renameSync(away, server.media);
  await nav.getByRole('button', { name: 'Scan media again' }).click();
  await expect(nav).not.toContainText('offline', { timeout: 30_000 });
  await expect(count(page)).toHaveText('8 items');
});

test('scan rules leave a folder out without marking its media missing', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'Scan rules of media' }).click();
  const dialog = page.getByRole('dialog', { name: 'Scan rules of «media»' });
  await dialog.getByLabel('Leave out').fill('Scans\n');
  await dialog.getByRole('button', { name: 'Save and scan' }).click();
  await expect(dialog).toBeHidden();
  // A new file in the left-out folder is not cataloged, and the media already
  // there stay (8 items, none missing).
  copyFileSync(join(server.media, '2024/exif-digitized-only.jpg'), join(server.media, 'Scans/extra.jpg'));
  await nav.getByRole('button', { name: 'Scan media again' }).click();
  await expect(page.getByRole('status', { name: 'Jobs' })).toContainText('0 missing', { timeout: 30_000 });
  await expect(count(page)).toHaveText('8 items');

  // Without rules the new file is found.
  await nav.getByRole('button', { name: 'Scan rules of media' }).click();
  await expect(dialog.getByLabel('Leave out')).toHaveValue('Scans');
  await dialog.getByLabel('Leave out').fill('');
  await dialog.getByRole('button', { name: 'Save and scan' }).click();
  await expect(count(page)).toHaveText('9 items', { timeout: 30_000 });

  // Automatic rescans are remembered per folder.
  await nav.getByRole('button', { name: 'Scan rules of media' }).click();
  await dialog.getByLabel('Rescan automatically').selectOption({ label: 'Every hour' });
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(dialog).toBeHidden();
  await nav.getByRole('button', { name: 'Scan rules of media' }).click();
  await expect(dialog.getByLabel('Rescan automatically')).toHaveValue('60');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});

test('the settings show the limits and what was measured', async () => {
  await page.getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog', { name: 'Settings' });
  await dialog.getByText('Performance').click();
  await expect(dialog.getByText('Served from the cache')).toBeVisible();
  await expect(dialog).toContainText('for scans and imports');
  await expect(dialog).toContainText('p95');
  // AGPL-3.0 section 13: the source is offered to users of the service.
  await expect(dialog.getByRole('link', { name: 'Source code' })).toHaveAttribute(
    'href',
    'https://github.com/pblumer/imgstow',
  );
  await dialog.getByRole('button', { name: 'Close' }).first().click();
});
