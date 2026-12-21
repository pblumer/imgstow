// First start (QA-04): the first administrator with the setup link, the library with a
// referenced folder, scan, browse the real folder tree and the details of a
// medium. Originals stay byte- and time-identical.
import { expect, test, type Page } from '@playwright/test';
import { count, setUpAdmin, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let before: Record<string, string>;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  before = snapshot(server.media);
  page = await browser.newPage();
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

test('the setup link creates the administrator and leaves the address bar clean', async () => {
  await setUpAdmin(page, server);
  await expect(page.getByRole('heading', { name: 'Set up your library' })).toBeVisible();
  expect(page.url()).not.toContain('setup=');
});

test('onboarding adds the folder and scans it', async () => {
  await page.getByLabel('Library name').fill('Family');
  await page.locator('#onboarding-folder').fill(server.media);
  await page.getByRole('button', { name: 'Add folder and start scanning' }).click();
  const grid = page.getByRole('listbox', { name: 'Media, newest first' });
  await expect(grid).toBeVisible();
  // 8 files with media extensions; the broken one is cataloged too.
  await expect(count(page)).toHaveText('8 items', { timeout: 30_000 });
  await expect(page.getByRole('banner')).toContainText('Anna');
});

test('the folder tree shows the real folders', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  // The folder is opened on its first level.
  await expect(nav.getByRole('button', { name: 'Hide subfolders of media' })).toBeVisible();
  await expect(nav.getByRole('button', { name: /^2024/ })).toBeVisible();
  await nav.getByRole('button', { name: /^Scans/ }).click();
  await expect(count(page)).toHaveText('2 items');
  await expect(page.getByRole('navigation', { name: 'Folder path' })).toContainText('Scans');
});

test('details show the file, its checksum and where it is stored', async () => {
  await page.getByRole('option', { name: /no-exif\.png/ }).click();
  const details = page.getByRole('complementary', { name: 'Details' });
  await expect(details).toContainText('no-exif.png');
  await expect(details).toContainText('SHA-256');
});

test('originals are never changed', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
