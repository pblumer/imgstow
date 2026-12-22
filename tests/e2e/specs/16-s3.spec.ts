// S3 storage (STO-02, ADR 0047): a bucket folder of an S3-compatible service is
// added from the sidebar, checked with the key, cataloged read-only and shown
// with the folders; a wrong key is refused with a reason. The key never
// appears again in the page.
import { cpSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { S3_ACCESS_KEY, S3_SECRET_KEY, startS3, type S3Server } from '../support/s3';
import { count, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let s3: S3Server;
let page: Page;
let bucketFolder: string;

test.beforeAll(async ({ browser }) => {
  const fixtures = fileURLToPath(new URL('../../fixtures/media/', import.meta.url));
  bucketFolder = mkdtempSync(join(tmpdir(), 'imgstow-e2e-s3-'));
  mkdirSync(join(bucketFolder, 'trip'), { recursive: true });
  mkdirSync(join(bucketFolder, 'other'), { recursive: true });
  cpSync(join(fixtures, 'exif-full-rot6.jpg'), join(bucketFolder, 'trip', 'lake.jpg'));
  cpSync(join(fixtures, 'video-rot90.mp4'), join(bucketFolder, 'trip', 'boat.mp4'));
  cpSync(join(fixtures, 'no-exif.png'), join(bucketFolder, 'other', 'elsewhere.png'));
  s3 = await startS3('family', bucketFolder);
  server = await startServer();
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
  await s3.stop();
  rmSync(bucketFolder, { recursive: true, force: true });
});

const dialog = () => page.getByRole('dialog', { name: 'Add S3 storage' });

async function fill(secret: string) {
  await dialog().getByLabel('Endpoint', { exact: true }).fill(s3.endpoint);
  await dialog().getByLabel('Bucket', { exact: true }).fill('family');
  await dialog().getByLabel('Folder in the bucket (optional)').fill('trip');
  await dialog().getByLabel('Access key ID', { exact: true }).fill(S3_ACCESS_KEY);
  await dialog().getByLabel('Secret access key', { exact: true }).fill(secret);
}

test('a wrong key is refused with a reason', async () => {
  await page.getByRole('button', { name: 'Add S3 storage' }).click();
  // This server provides no storage (ADR 0065): only own buckets are offered.
  await expect(dialog().getByRole('button', { name: 'Use the storage of this service' })).toHaveCount(0);
  await fill('not-the-right-secret');
  await dialog().getByRole('button', { name: 'Check, add and scan' }).click();
  await expect(dialog().getByRole('alert')).toContainText('the access key ID or the secret access key is wrong');
  await expect(dialog().getByLabel('Secret access key', { exact: true })).toHaveValue('');
  await dialog().getByRole('button', { name: 'Cancel' }).click();
});

test('a bucket folder is checked, added and scanned', async () => {
  await page.getByRole('button', { name: 'Add S3 storage' }).click();
  await fill(S3_SECRET_KEY);
  await dialog().getByRole('button', { name: 'Check, add and scan' }).click();
  await expect(dialog()).toBeHidden();
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await expect(nav.getByText('family/trip', { exact: true })).toBeVisible();
  // Eight media of the base library and the two of the bucket folder.
  await expect(count(page)).toHaveText('10 items', { timeout: 30_000 });
  // The import below finds the card's files by their checksums: the scan
  // must have finished, not only listed the media.
  await expect(page.getByRole('status', { name: 'Jobs' })).toContainText(/Scan of family\/trip finished/, {
    timeout: 30_000,
  });
  const grid = page.locator('[role="listbox"][aria-multiselectable="true"]');
  await expect(grid.getByRole('option', { name: /^lake\.jpg/ })).toBeVisible();
  await expect(grid.getByRole('option', { name: /^boat\.mp4/ })).toBeVisible();
  await expect(grid.getByRole('option', { name: /^elsewhere\.png/ })).toHaveCount(0);
  expect(await page.content()).not.toContain(S3_SECRET_KEY);
});

test('a photo from the bucket opens in the viewer', async () => {
  const grid = page.locator('[role="listbox"][aria-multiselectable="true"]');
  await grid.getByRole('option', { name: /^lake\.jpg/ }).dblclick();
  const viewer = page.getByRole('dialog', { name: 'Viewer' });
  await expect(viewer.locator('img').first()).toHaveJSProperty('complete', true);
  const width = await viewer.locator('img').first().evaluate((img: HTMLImageElement) => img.naturalWidth);
  expect(width).toBeGreaterThan(0);
  await page.keyboard.press('Escape');
});

test('managed S3 storage takes imports from a memory card', async () => {
  // ADR 0048: an empty folder in the bucket becomes managed storage.
  await page.getByRole('button', { name: 'Add S3 storage' }).click();
  await dialog().getByLabel('Endpoint', { exact: true }).fill(s3.endpoint);
  await dialog().getByLabel('Bucket', { exact: true }).fill('family');
  await dialog().getByLabel('Folder in the bucket (optional)').fill('imports');
  await dialog().getByLabel('Access key ID', { exact: true }).fill(S3_ACCESS_KEY);
  await dialog().getByLabel('Secret access key', { exact: true }).fill(S3_SECRET_KEY);
  await dialog().getByLabel('Import into this storage (managed)').check();
  await expect(dialog()).toContainText('The bucket or folder must be empty.');
  await dialog().getByRole('button', { name: 'Check, add and scan' }).click();
  await expect(dialog()).toBeHidden();
  await expect(page.getByRole('status', { name: 'Jobs' })).toContainText(/Scan of family\/imports finished/, {
    timeout: 30_000,
  });

  await page.getByRole('button', { name: 'Import…' }).click();
  const importDialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await expect(importDialog).toContainText(`Copies go to ${s3.endpoint}/family/imports/`);
  await importDialog.locator('#import-source').fill(server.card);
  await importDialog.getByRole('button', { name: 'Prepare preview' }).click();
  // Two of the three card files are already in the library.
  await importDialog.getByRole('button', { name: 'Import 1 file' }).click({ timeout: 30_000 });
  await expect(importDialog).toContainText('1 file was imported.', { timeout: 30_000 });
  await importDialog.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('11 items');
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await expect(nav.getByText('family/imports', { exact: true })).toBeVisible();
});

test('with several managed storages the import asks where to copy to', async () => {
  await page.getByRole('button', { name: 'Add S3 storage' }).click();
  await dialog().getByLabel('Endpoint', { exact: true }).fill(s3.endpoint);
  await dialog().getByLabel('Bucket', { exact: true }).fill('family');
  await dialog().getByLabel('Folder in the bucket (optional)').fill('archive');
  await dialog().getByLabel('Access key ID', { exact: true }).fill(S3_ACCESS_KEY);
  await dialog().getByLabel('Secret access key', { exact: true }).fill(S3_SECRET_KEY);
  await dialog().getByLabel('Import into this storage (managed)').check();
  await dialog().getByRole('button', { name: 'Check, add and scan' }).click();
  await expect(dialog()).toBeHidden();

  await page.getByRole('button', { name: 'Import…' }).click();
  const importDialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  const target = importDialog.getByLabel('Copy into');
  // Both managed storages, not the referenced folder of the bucket.
  await expect(target.locator('option')).toHaveCount(2);
  await expect(target.locator('option')).toHaveText([/^family\/imports/, /^family\/archive/]);
  await target.selectOption({ label: `family/archive — ${s3.endpoint}/family/archive/` });
  await importDialog.locator('#import-source').fill(server.card);
  await importDialog.getByRole('button', { name: 'Prepare preview' }).click();
  // Everything on the card is in the library by now.
  await expect(importDialog).toContainText(/already in the library/, { timeout: 30_000 });
  await expect(target).toHaveCount(0);
  await page.keyboard.press('Escape');
});

test('a selected photo is copied into the bucket and keeps both copies', async () => {
  // ADR 0049: the medium stays one and gains a location.
  const grid = page.locator('[role="listbox"][aria-multiselectable="true"]');
  await grid.getByRole('option', { name: /^exif-south-west\.jpg/ }).first().click();
  const details = page.getByRole('complementary', { name: 'Details' });
  await details.getByRole('button', { name: 'Copy to storage…' }).click();
  const transfer = page.getByRole('dialog', { name: 'Copy or move to other storage' });
  await expect(transfer.getByLabel('Copy into')).toHaveValue(/.+/);
  await transfer.getByLabel('Copy into').selectOption({ label: `family/imports — ${s3.endpoint}/family/imports/` });
  await transfer.getByRole('button', { name: 'Prepare' }).click();
  await expect(transfer).toContainText('To copy: 1 (');
  await transfer.getByRole('button', { name: 'Start' }).click();
  await expect(transfer).toContainText('Copied: 1.', { timeout: 30_000 });
  await transfer.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('11 items');
  await expect(details).toContainText('family/imports/');
});

test('a whole folder is copied, and what is there already is left out', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'Copy storage…' }).click();
  const transfer = page.getByRole('dialog', { name: 'Copy or move to other storage' });
  await transfer.getByLabel('Everything in').first().check();
  await transfer.locator('#transfer-from').selectOption({ label: 'family/trip' });
  await transfer.getByLabel('Copy into').selectOption({ label: `family/archive — ${s3.endpoint}/family/archive/` });
  await transfer.getByRole('button', { name: 'Prepare' }).click();
  await expect(transfer).toContainText('To copy: 2 (');
  await transfer.getByRole('button', { name: 'Start' }).click();
  await expect(transfer).toContainText('Copied: 2.', { timeout: 30_000 });
  await transfer.getByRole('button', { name: 'Close' }).last().click();
  // Again: nothing left to copy.
  await nav.getByRole('button', { name: 'Copy storage…' }).click();
  await transfer.getByLabel('Everything in').first().check();
  await transfer.locator('#transfer-from').selectOption({ label: 'family/trip' });
  await transfer.getByLabel('Copy into').selectOption({ label: `family/archive — ${s3.endpoint}/family/archive/` });
  await transfer.getByRole('button', { name: 'Prepare' }).click();
  await expect(transfer).toContainText('Nothing to copy: everything is there already.');
  await expect(transfer).toContainText('There already: 2.');
  await transfer.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('11 items');
});

test('a photo from the bucket is kept offline and found with the storage filter', async () => {
  // ADR 0050: pinned media are copied to this computer and checked.
  const grid = page.locator('[role="listbox"][aria-multiselectable="true"]');
  await grid.getByRole('option', { name: /^boat\.mp4/ }).first().click();
  const details = page.getByRole('complementary', { name: 'Details' });
  await expect(details).toContainText('Not kept offline');
  await details.getByRole('button', { name: 'Keep offline' }).click();
  await expect(details).toContainText('Kept offline, stored on this computer', { timeout: 30_000 });
  await expect(details.getByRole('button', { name: 'Stop keeping offline' })).toBeVisible();

  const storage = page.getByRole('combobox', { name: 'Storage' });
  await storage.selectOption({ label: 'Kept offline' });
  // Offline copies go by content: the same video imported from the card
  // earlier is readable offline too.
  await expect(count(page)).toHaveText('2 items');
  await expect(grid.getByRole('option', { name: /^lake\.jpg/ })).toHaveCount(0);
  await storage.selectOption({ label: 'In buckets' });
  await expect(grid.getByRole('option', { name: /^boat\.mp4/ }).first()).toBeVisible();
  await storage.selectOption({ label: 'All storage' });
  await expect(count(page)).toHaveText('11 items');

  // The settings show what is stored and the measured traffic per bucket.
  await page.getByRole('button', { name: 'Settings' }).click();
  const settings = page.getByRole('dialog', { name: 'Settings' });
  const offline = settings.getByRole('group', { name: 'Offline copies and storage' });
  await offline.locator('summary').click();
  await expect(offline.getByRole('status')).toContainText('Pinned: 1 media');
  await expect(offline.getByRole('status')).toContainText('Stored: 1');
  await expect(offline).toContainText('requests');
  await expect(offline).toContainText('downloaded');
  await page.keyboard.press('Escape');

  // Stop: the copy goes, the medium stays.
  await grid.getByRole('option', { name: /^boat\.mp4/ }).first().click();
  await details.getByRole('button', { name: 'Stop keeping offline' }).click();
  await expect(details).toContainText('Not kept offline');
  await expect(count(page)).toHaveText('11 items');
});

// Provided storage of the cloud profile (ADR 0065): offered when the server
// says it provides storage. Here `/system` is made to say so; the real server
// provides none and refuses, and the dialog shows why. Adding it for real is
// covered by `provided_storage_keeps_each_tenant_in_its_prefix` and the
// cloud Compose smoke test.
test('the storage of the service is offered when the server provides it', async () => {
  await page.route('**/api/v1/system', async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...(await response.json()), provided_storage: true } });
  });
  await page.reload();
  await page.getByRole('button', { name: 'Add S3 storage' }).click();
  await expect(dialog()).toContainText('This service provides storage.');
  await expect(dialog()).toContainText('Or add a bucket of your own:');
  const sent = page.waitForRequest((r) => r.method() === 'POST' && /\/libraries\/[^/]+\/provided-storage$/.test(r.url()));
  await dialog().getByRole('button', { name: 'Use the storage of this service' }).click();
  expect((await sent).postDataJSON()).toEqual({ display_name: null });
  await expect(dialog().getByRole('alert')).toContainText('this installation provides no storage');
  await dialog().getByRole('button', { name: 'Cancel' }).click();
  await page.unroute('**/api/v1/system');
});
