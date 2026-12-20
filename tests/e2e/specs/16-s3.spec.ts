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
