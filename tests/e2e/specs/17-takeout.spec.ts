// Import of a Google Takeout export (IMP-03, ADR 0051): the export is
// recognised, the preview shows what its JSON data brings, media in the
// Google Photos trash are left out, and albums and favourites come along.
// Archives (ZIP/TGZ) are covered by the integration tests.
import { cpSync, mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { count, repo, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let takeout: string;

function put(fixture: string, dest: string): void {
  mkdirSync(dirname(dest), { recursive: true });
  cpSync(join(repo, 'tests/fixtures/media', fixture), dest);
}

function json(dest: string, value: unknown): void {
  mkdirSync(dirname(dest), { recursive: true });
  writeFileSync(dest, JSON.stringify(value));
}

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  takeout = join(server.root, 'Downloads', 'Takeout');
  const photos = join(takeout, 'Google Photos');
  const taken = { timestamp: '1559585700' };
  put('similar-other.jpg', join(photos, 'Photos from 2019/similar-other.jpg'));
  json(join(photos, 'Photos from 2019/similar-other.jpg.supplemental-metadata.json'), {
    title: 'similar-other.jpg',
    photoTakenTime: taken,
    favorited: true,
  });
  put('similar-crop.jpg', join(photos, 'Photos from 2019/similar-crop.jpg'));
  put('similar-other.jpg', join(photos, 'Summer/similar-other.jpg'));
  json(join(photos, 'Summer/similar-other.jpg.json'), { title: 'similar-other.jpg', photoTakenTime: taken });
  json(join(photos, 'Summer/metadata.json'), { title: 'Summer' });
  put('similar-base.jpg', join(photos, 'Trash/similar-base.jpg'));
  json(join(photos, 'Trash/similar-base.jpg.json'), {
    title: 'similar-base.jpg',
    photoTakenTime: taken,
    trashed: true,
  });
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

test('a Takeout export is recognised and previewed with its JSON data', async () => {
  await page.getByRole('button', { name: 'Import…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#managed-folder').fill(join(server.root, 'Library'));
  await dialog.getByRole('button', { name: 'Set up folder' }).click();
  await expect(dialog).toContainText('Google Takeout is recognised');
  await dialog.locator('#import-source').fill(join(server.root, 'Downloads'));
  await dialog.getByRole('button', { name: 'Prepare preview' }).click();
  await expect(dialog.getByRole('button', { name: 'Import 2 files' })).toBeVisible({ timeout: 30_000 });
  const section = dialog.getByRole('region', { name: 'Google Takeout export' });
  await expect(section).toContainText('JSON data for 2 of 3 media');
  await expect(section).toContainText('1 album');
  await expect(section).toContainText('1 favourite');
  await expect(section).toContainText('1 in the Google Photos trash, left out');
});

test('the import brings albums and favourites along', async () => {
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.getByRole('button', { name: 'Import 2 files' }).click();
  await expect(dialog).toContainText('2 files were imported.', { timeout: 30_000 });
  await dialog.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('10 items');
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: /^Summer/ }).click();
  await expect(count(page)).toHaveText('1 item');
  await page.locator('[role="listbox"][aria-multiselectable="true"]').getByRole('option').first().click();
  const details = page.getByRole('complementary', { name: 'Details' });
  await expect(details.getByRole('button', { name: 'Favourite' })).toHaveAttribute('aria-pressed', 'true');
});
