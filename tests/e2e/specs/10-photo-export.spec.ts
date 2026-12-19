// Export of edited photos (EDIT-01, QA-04: export; M2 gate: a real export
// file). From the editor the current variant is exported, from the grid the
// selection; the files are checked on disk with libvips, names never collide,
// a broken file is skipped with a note, and the originals stay byte-identical.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { setUpLibrary, snapshot, startServer, type Server } from '../support/server';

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

const NAME = 'exif-full-rot6.jpg';
const grid = () => page.locator('[role="listbox"][aria-multiselectable="true"]');
const editor = () => page.getByRole('dialog', { name: `Edit ${NAME}` });
const exportDialog = () => page.getByRole('dialog', { name: /^Export \d+ photos?$/ });

/** A field of `vipsheader`. */
function header(file: string, field: string): string {
  return execFileSync('vipsheader', ['-f', field, file], { env: { ...process.env, VIPS_WARNING: '0' } })
    .toString()
    .trim();
}

/** The one export folder created in `parent` since the last call. */
function newest(parent: string): string {
  const folders = readdirSync(parent).filter((n) => n.startsWith('imgstow-photos-')).sort();
  return join(parent, folders[folders.length - 1]!);
}

test('the editor exports the edited photo as PNG with a sidecar', async () => {
  await grid()
    .getByRole('option', { name: new RegExp(`^${NAME.replace('.', '\\.')}`) })
    .dblclick();
  await page.getByRole('dialog', { name: 'Viewer' }).getByRole('button', { name: 'Edit' }).click();
  await expect(editor()).toBeVisible();
  await editor().getByRole('checkbox', { name: 'Black and white' }).check();
  await expect(editor().getByText('Revision 1 of 1')).toBeVisible();

  await editor().getByRole('button', { name: 'Export…' }).click();
  await expect(page.getByRole('dialog', { name: 'Export 1 photo' })).toBeVisible();
  await exportDialog().getByLabel('Format').selectOption('png');
  await expect(exportDialog().getByLabel('Quality')).toHaveCount(0);
  // A library folder is refused.
  await exportDialog().locator('#photo-export-parent').fill(join(server.media, 'Scans'));
  await exportDialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(exportDialog().getByRole('alert')).toBeVisible();

  const parent = join(server.root, 'photos');
  mkdirSync(parent);
  await exportDialog().locator('#photo-export-parent').fill(parent);
  await exportDialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(exportDialog().getByRole('status')).toContainText('1 photo exported', { timeout: 30_000 });

  const folder = newest(parent);
  expect(readdirSync(folder).sort()).toEqual(['exif-full-rot6.png', 'exif-full-rot6.xmp']);
  const png = join(folder, 'exif-full-rot6.png');
  // Orientation 6 applied once: displayed as portrait, full size.
  expect([header(png, 'width'), header(png, 'height')]).toEqual(['48', '64']);
  expect(header(png, 'icc-profile-data')).not.toBe('');
  // Black and white: the channels of a pixel agree.
  const [r, g, b] = execFileSync('vips', ['getpoint', png, '30', '40'], { env: { ...process.env, VIPS_WARNING: '0' } })
    .toString()
    .trim()
    .split(/\s+/)
    .map(Number);
  expect(Math.max(Math.abs(r! - g!), Math.abs(g! - b!))).toBeLessThanOrEqual(2);
  const xmp = readFileSync(join(folder, 'exif-full-rot6.xmp'), 'utf8');
  expect(xmp).toContain('exif:DateTimeOriginal="2023-07-14T18:30:05+02:00"');
  expect(xmp).not.toContain('GPS');

  await page.keyboard.press('Escape');
  await expect(exportDialog()).toBeHidden();
  await expect(editor()).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(editor()).toBeHidden();
  await page.keyboard.press('Escape');
});

test('the grid and the viewer show the edit, the editor compares with the original', async () => {
  const thumb = grid()
    .getByRole('option', { name: new RegExp(`^${NAME.replace('.', '\\.')}`) })
    .locator('img');
  await expect(thumb).toHaveAttribute('src', /\/thumbnail\?e=/);
  const src = await thumb.getAttribute('src');
  const edited = await page.request.get(new URL(src!, page.url()).href);
  const original = await page.request.get(new URL(src!.replace(/\?.*$/, '?original=true'), page.url()).href);
  expect(edited.ok() && original.ok()).toBeTruthy();
  expect(Buffer.compare(await edited.body(), await original.body())).not.toBe(0);

  await thumb.dblclick();
  const viewer = page.getByRole('dialog', { name: 'Viewer' });
  await expect(viewer.locator('img.high')).toHaveAttribute('src', /\/preview\?e=/);
  await viewer.getByRole('button', { name: 'Edit' }).click();
  await editor().getByRole('button', { name: 'Before' }).click();
  await expect(editor().locator('img.picture')).toHaveAttribute('src', /\/preview\?original=true$/);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(viewer).toBeHidden();
});

test('the grid exports the selection; names stay unique and broken files are skipped', async () => {
  await grid().getByRole('option').first().click();
  await page.keyboard.press('Control+a');
  await page.getByRole('button', { name: 'Export photos…' }).click();
  // Eight media, the video left out.
  await expect(page.getByRole('dialog', { name: 'Export 7 photos' })).toBeVisible();
  await exportDialog().getByLabel('Format').selectOption('jpeg');
  await exportDialog().getByLabel('Size').selectOption('custom');
  await exportDialog().getByRole('spinbutton', { name: 'Long edge in pixels' }).fill('20');
  await exportDialog().getByRole('checkbox', { name: /^Rating, keywords/ }).uncheck();
  await expect(exportDialog().getByRole('checkbox', { name: 'Include the location (GPS)' })).toBeDisabled();
  await exportDialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(exportDialog().getByRole('status').filter({ hasText: 'exported' })).toContainText('6 photos exported', { timeout: 60_000 });
  await expect(exportDialog().getByRole('status').filter({ hasText: 'exported' })).toContainText('1 medium skipped');

  const folder = newest(join(server.root, 'photos'));
  const files = readdirSync(folder).sort();
  expect(files).toHaveLength(6);
  expect(files).toContain('exif-south-west.jpg');
  expect(files).toContain('exif-south-west-2.jpg');
  expect(files.every((f) => f.endsWith('.jpg'))).toBeTruthy();
  for (const f of files) {
    const edge = Math.max(Number(header(join(folder, f), 'width')), Number(header(join(folder, f), 'height')));
    expect(edge, f).toBe(20);
  }
  await page.keyboard.press('Escape');
});

test('originals are untouched', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
