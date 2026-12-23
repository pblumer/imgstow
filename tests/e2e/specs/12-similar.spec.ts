// Similar photos (LIB-03.5, ADR 0039): photos that look alike are grouped in
// the background; nothing is chosen in advance, chosen photos go to the trash
// and a group can be marked as checked. Files in the folder stay untouched.
import { cpSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let before: Record<string, string>;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await browser.newPage();
  await setUpLibrary(page, server);
  // A picture, a smaller recompressed copy of it and an unrelated one, added
  // to the folder and scanned.
  const fixtures = fileURLToPath(new URL('../../fixtures/media/', import.meta.url));
  mkdirSync(join(server.media, 'Similar'));
  for (const name of ['base', 'small', 'other']) {
    cpSync(join(fixtures, `similar-${name}.jpg`), join(server.media, 'Similar', `${name}.jpg`));
  }
  before = snapshot(server.media);
  await page.getByRole('navigation', { name: 'Library navigation' }).getByRole('button', { name: 'Scan media again' }).click();
  await expect(count(page)).toHaveText('11 items', { timeout: 30_000 });
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

const dialog = () => page.getByRole('dialog', { name: 'Similar photos' });
const group = () => dialog().getByRole('region', { name: /similar photos?$/ }).filter({ hasText: 'Similar/small.jpg' });

test('similar photos are grouped, with nothing chosen in advance', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'Similar photos' }).click();
  // Photos are compared in the background after the scan.
  await expect(async () => {
    await dialog().getByRole('button', { name: 'Refresh' }).click();
    await expect(group()).toBeVisible({ timeout: 1000 });
  }).toPass({ timeout: 30_000 });
  await expect(group()).toContainText('Similar/base.jpg');
  await expect(group()).not.toContainText('Similar/other.jpg');
  await expect(group().getByRole('checkbox', { checked: true })).toHaveCount(0);
  await expect(group().getByRole('button', { name: /to trash$/ })).toBeDisabled();
});

test('a chosen photo moves to the trash and the rest is kept', async () => {
  const small = group().locator('label').filter({ hasText: 'Similar/small.jpg' });
  await small.getByRole('checkbox').check();
  await group().getByRole('button', { name: 'Move 1 to trash' }).click();
  await expect(page.getByRole('status').filter({ hasText: '1 photo moved to the trash' })).toBeVisible();
  await expect(dialog().getByRole('region', { name: /similar photos?$/ }).filter({ hasText: 'Similar/base.jpg' })).toHaveCount(0);
  await dialog().getByRole('button', { name: 'Close' }).last().click();
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await expect(nav.getByRole('button', { name: /^Trash/ })).toContainText('1');
});

test('a group can be marked as checked and shown again', async () => {
  // Back from the trash, the group is there again.
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: /^Trash/ }).click();
  await page.getByRole('option', { name: /^small\.jpg/ }).click();
  await page.getByRole('complementary', { name: 'Details' }).getByRole('button', { name: 'Restore' }).click();
  // The view reads the groups once when it opens, so the photo must be back.
  await expect(page.getByRole('status').filter({ hasText: '1 medium restored' })).toBeVisible();
  await nav.getByRole('button', { name: 'Similar photos' }).click();
  await group().getByRole('button', { name: 'Checked, keep all' }).click();
  await expect(group()).toHaveCount(0);
  const tabs = dialog().getByRole('group', { name: 'Similar photos' });
  await tabs.getByRole('button', { name: /^Checked/ }).click();
  await group().getByRole('button', { name: 'Review again' }).click();
  await expect(group()).toHaveCount(0);
  await tabs.getByRole('button', { name: 'To review' }).click();
  await expect(group()).toBeVisible();
});

test('the folder is only read', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
