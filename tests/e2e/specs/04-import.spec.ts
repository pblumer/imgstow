// Import from a memory card into a managed folder (QA-04: import). Duplicates
// already in the library are skipped; the source is only read.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let card: Record<string, string>;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  card = snapshot(server.card);
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

test('the managed folder is set up once', async () => {
  await page.getByRole('button', { name: 'Import…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#managed-folder').fill(join(server.root, 'Library'));
  await dialog.getByRole('button', { name: 'Set up folder' }).click();
  await expect(dialog.locator('#import-source')).toBeVisible();
});

test('the preview shows what is new and what is already there', async () => {
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#import-source').fill(server.card);
  await dialog.getByRole('button', { name: 'Prepare preview' }).click();
  // Two of the three card files are already in the library.
  await expect(dialog.getByRole('button', { name: 'Import 1 file' })).toBeVisible({ timeout: 30_000 });
});

test('the import copies, verifies and catalogs the new file', async () => {
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.getByRole('button', { name: 'Import 1 file' }).click();
  await expect(dialog).toContainText('1 file was imported.', { timeout: 30_000 });
  await expect(dialog).toContainText('2 were already in the library.');
  await dialog.getByRole('button', { name: 'Close' }).last().click();
  await expect(count(page)).toHaveText('9 items');
  expect(existsSync(join(server.root, 'Library'))).toBe(true);
});

test('a smart album finds what came from the card', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'New smart album' }).click();
  const dialog = page.getByRole('dialog', { name: 'New smart album' });
  await dialog.getByRole('textbox', { name: 'Name' }).fill('From the card');
  const sources = dialog.getByRole('group', { name: 'Import source' });
  // The card folder, with the one medium it brought (the others were there already).
  const source = sources.getByRole('checkbox');
  await expect(source).toHaveCount(1);
  await source.check();
  await expect(dialog).toContainText('1 medium matches right now.');
  await dialog.getByRole('button', { name: 'Create' }).click();
  await nav.getByRole('button', { name: /^From the card/ }).click();
  await expect(count(page)).toHaveText('1 item');
  await expect(page.locator('.rule')).toContainText('Imported from:');
});

test('marks of an imported file are written to an XMP sidecar next to it', async () => {
  // The smart album shows the one imported medium.
  const details = page.getByRole('complementary', { name: 'Details' });
  await page.locator('[role="listbox"][aria-multiselectable="true"]').getByRole('option').first().click();
  await expect(details).toContainText('IMG_0001.jpg');
  // The tag right after the stars, while the rating is still on its way (its
  // answer held back for a second): one's own changes go out one after the
  // other, never as a conflict with oneself.
  let held = false;
  await page.route('**/assets/changes', async (route) => {
    if (!held) {
      held = true;
      const response = await route.fetch();
      await new Promise((r) => setTimeout(r, 1000));
      await route.fulfill({ response });
    } else {
      await route.continue();
    }
  });
  await details.getByRole('button', { name: '4 stars' }).click();
  await details.getByRole('combobox', { name: 'Add tag' }).fill('Trips/Card');
  await details.getByRole('button', { name: 'Add tag' }).click();
  await expect(details).toContainText('Trips/Card');
  await expect(details.getByRole('button', { name: '4 stars' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('dialog', { name: 'Changed elsewhere' })).toHaveCount(0);
  await page.unroute('**/assets/changes');
  const library = join(server.root, 'Library');
  const sidecar = () =>
    (readdirSync(library, { recursive: true }) as string[]).find((p) => p.endsWith('.xmp') && !p.startsWith('.imgstow'));
  await expect.poll(sidecar).toBeTruthy();
  await expect
    .poll(() => readFileSync(join(library, sidecar()!), 'utf8'))
    .toContain('<rdf:li>Trips|Card</rdf:li>');
  expect(readFileSync(join(library, sidecar()!), 'utf8')).toContain('xmp:Rating="4"');
  await expect(details).toContainText('Marks are in the XMP sidecar next to the file');
  // Referenced folders are never written: no sidecar appears there.
  expect((readdirSync(server.media, { recursive: true }) as string[]).filter((p) => p.endsWith('.xmp'))).toEqual([]);
});

test('the memory card is only read', async () => {
  expect(snapshot(server.card)).toEqual(card);
});

/** Media files in the managed folder (its hidden work area left out). */
function libraryFiles(): string[] {
  const root = join(server.root, 'Library');
  return (readdirSync(root, { recursive: true }) as string[])
    .map((p) => p.replaceAll('\\', '/'))
    .filter((p) => !p.startsWith('.imgstow') && /\.(jpe?g|png|heic|mp4|mov|avif)$/i.test(p));
}

test('removing for good can delete the imported file, after confirmation', async () => {
  expect(libraryFiles()).toHaveLength(1);
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  const details = page.getByRole('complementary', { name: 'Details' });
  await nav.getByRole('button', { name: /^From the card/ }).click();
  await page.locator('[role="listbox"][aria-multiselectable="true"]').getByRole('option').first().click();
  await details.getByRole('button', { name: 'Move to trash' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Move to trash' }).click();
  expect(libraryFiles()).toHaveLength(1);

  await nav.getByRole('button', { name: /^Trash/ }).click();
  await page.locator('[role="listbox"][aria-multiselectable="true"]').getByRole('option').first().click();
  await details.getByRole('button', { name: 'Remove for good' }).click();
  const dialog = page.getByRole('dialog', { name: 'Remove 1 medium for good?' });
  const option = dialog.getByRole('checkbox', { name: /Also delete its file in the managed folder/ });
  await expect(option).not.toBeChecked();
  await option.check();
  await expect(dialog).toContainText('their files in managed folders are deleted');
  await dialog.getByRole('button', { name: 'Remove for good' }).click();
  await expect(page.getByRole('status').filter({ hasText: '1 file deleted' })).toBeVisible();
  expect(libraryFiles()).toHaveLength(0);
});

test('files from this computer are uploaded and imported like a card', async () => {
  const fixtures = fileURLToPath(new URL('../../fixtures/media/', import.meta.url));
  await page.getByRole('button', { name: 'Import…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.getByRole('radio', { name: 'Files from this computer' }).check();
  // Two new photos, one already in the library, and a file that is no medium.
  await dialog.locator('input[type="file"]').setInputFiles([
    join(fixtures, 'iptc-latin1.jpg'),
    join(fixtures, 'xmp-iptc.jpg'),
    join(fixtures, 'exif-south-west.jpg'),
    join(fixtures, 'sidecar.xmp'),
  ]);
  await expect(dialog).toContainText('4 files selected');
  await dialog.getByRole('button', { name: 'Upload and prepare preview' }).click();
  await expect(dialog.getByRole('button', { name: 'Import 2 files' })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole('status').filter({ hasText: '1 file was left out' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Import 2 files' }).click();
  await expect(dialog).toContainText('2 files were imported.', { timeout: 30_000 });
  await expect(dialog).toContainText('1 was already in the library.');
  await dialog.getByRole('button', { name: 'Close' }).last().click();
  expect(libraryFiles().sort()).toEqual([expect.stringMatching(/iptc-latin1\.jpg$/), expect.stringMatching(/xmp-iptc\.jpg$/)]);
});

test('dropping files on the window opens the import with them', async () => {
  const transfer = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.items.add(new File([new Uint8Array([0xff, 0xd8, 0xff])], 'dropped.jpg', { type: 'image/jpeg' }));
    return data;
  });
  const shell = page.locator('.shell');
  await shell.dispatchEvent('dragover', { dataTransfer: transfer });
  await expect(page.getByText('Drop to import into the managed folder')).toBeVisible();
  await shell.dispatchEvent('drop', { dataTransfer: transfer });
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await expect(dialog.getByRole('radio', { name: 'Files from this computer' })).toBeChecked();
  await expect(dialog).toContainText('1 file selected');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});
