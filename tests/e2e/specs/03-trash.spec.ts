// Trash and restore (QA-04). Moving to the trash is a catalog state: the file
// in the referenced folder stays where it is.
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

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

const details = () => page.getByRole('complementary', { name: 'Details' });
const nav = () => page.getByRole('navigation', { name: 'Library navigation' });

test('a medium moves to the trash after confirmation', async () => {
  await page.getByRole('option', { name: /^photo\.avif/ }).click();
  await details().getByRole('button', { name: 'Move to trash' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect(count(page)).toHaveText('7 items');
  await expect(page.getByRole('option', { name: /^photo\.avif/ })).toHaveCount(0);
});

test('the trash shows it and restore brings it back', async () => {
  await nav().getByRole('button', { name: /^Trash/ }).click();
  await expect(count(page)).toHaveText('1 item');
  await page.getByRole('option', { name: /^photo\.avif/ }).click();
  await details().getByRole('button', { name: 'Restore' }).click();
  await expect(count(page)).toHaveText('0 items');
  await nav().getByRole('button', { name: /^All media/ }).click();
  await expect(count(page)).toHaveText('8 items');
});

test('identical media are found and resolved by decision', async () => {
  await nav().getByRole('button', { name: /^Duplicates/ }).click();
  const dialog = page.getByRole('dialog', { name: 'Identical media' });
  await expect(dialog).toContainText('2 identical files');
  await dialog.getByRole('button', { name: 'Keep, 1 to trash' }).click();
  await expect(dialog).toContainText('No identical media found.');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(count(page)).toHaveText('7 items');
});

test('files in the folder are never moved or changed', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
