// Import of a folder exported from Apple Photos (IMP-02, ADR 0052): the XMP
// sidecar is shown in the preview, copied next to the imported file, and its
// title is read. Live Photo pairs are covered by the integration tests.
import { cpSync, existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { count, repo, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;

const xmp = `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/">
<photoshop:DateCreated>2019-06-03T18:15:00+02:00</photoshop:DateCreated>
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">Evening at the lake</rdf:li></rdf:Alt></dc:title>
</rdf:Description></rdf:RDF></x:xmpmeta>`;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  const folder = join(server.root, 'Apple export', 'Zürich');
  mkdirSync(folder, { recursive: true });
  cpSync(join(repo, 'tests/fixtures/media/similar-burst.jpg'), join(folder, 'IMG_0101.jpg'));
  writeFileSync(join(folder, 'IMG_0101.xmp'), xmp);
  writeFileSync(join(folder, 'IMG_0101.AAE'), '<plist/>');
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

test('the XMP sidecar of an exported photo comes along', async () => {
  await page.getByRole('button', { name: 'Import…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#managed-folder').fill(join(server.root, 'Library'));
  await dialog.getByRole('button', { name: 'Set up folder' }).click();
  await dialog.locator('#import-source').fill(join(server.root, 'Apple export'));
  await dialog.getByRole('button', { name: 'Prepare preview' }).click();
  await expect(dialog.getByRole('button', { name: 'Import 1 file' })).toBeVisible({ timeout: 30_000 });
  await expect(dialog).toContainText('1 with an XMP sidecar, taken along');
  await dialog.getByRole('button', { name: 'Import 1 file' }).click();
  await expect(dialog).toContainText('1 file was imported.', { timeout: 30_000 });
  await dialog.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('9 items');
  // Filed by the time in the sidecar, with the sidecar next to it.
  expect(existsSync(join(server.root, 'Library', '2019', '06', 'IMG_0101.jpg.xmp'))).toBe(true);
  await page.getByRole('option', { name: /IMG_0101/ }).first().click();
  const details = page.getByRole('complementary', { name: 'Details' });
  await expect(details).toContainText('Evening at the lake');
});
