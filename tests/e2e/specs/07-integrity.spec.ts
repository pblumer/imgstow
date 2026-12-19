// Library check (OPS-01.3): the integrity report names missing and unknown
// files with a suggestion each, and changes nothing.
import { copyFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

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

async function runCheck() {
  await page.getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog', { name: 'Settings' });
  const start = dialog.getByRole('button', { name: 'Check now' });
  // The section stays open between visits.
  if (!(await start.isVisible())) await dialog.getByText('Library check', { exact: true }).first().click();
  await start.click();
  return dialog;
}

test('a library in order has nothing to report', async () => {
  const dialog = await runCheck();
  await expect(dialog.getByRole('status').filter({ hasText: 'No problems found' })).toBeVisible({ timeout: 30_000 });
  await dialog.getByRole('button', { name: 'Close' }).first().click();
});

test('missing and unknown files are reported with a suggestion, nothing is changed', async () => {
  // Another program removed one file and added one the library does not know.
  rmSync(join(server.media, 'Scans/photo.avif'));
  copyFileSync(join(server.media, 'Scans/no-exif.png'), join(server.media, 'Scans/new-scan.png'));
  const before = snapshot(server.media);

  const dialog = await runCheck();
  const findings = dialog.getByRole('list', { name: 'Library check' });
  await expect(findings.getByRole('listitem')).toHaveCount(2, { timeout: 30_000 });
  await expect(findings).toContainText('File missing');
  await expect(findings).toContainText('media/Scans/photo.avif');
  await expect(findings).toContainText('Not in the library');
  await expect(findings).toContainText('media/Scans/new-scan.png');
  await expect(findings).toContainText('Unknown files are never deleted.');
  await dialog.getByRole('button', { name: 'Close' }).first().click();
  await expect(page.getByText('Library check: 2 findings')).toBeVisible();

  expect(snapshot(server.media)).toEqual(before);
  await expect(count(page)).toHaveText('8 items');
});
