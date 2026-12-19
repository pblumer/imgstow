// Viewer (LIB-02.5): open from the grid, preview image, previous/next,
// zoom, video playback with byte ranges, compare and close. Read-only.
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

const viewer = () => page.getByRole('dialog', { name: 'Viewer' });
const grid = () => page.locator('[role="listbox"][aria-multiselectable="true"]');

test('a double click opens the preview, arrows move, Escape closes', async () => {
  await grid().getByRole('option', { name: /^no-exif\.png/ }).dblclick();
  await expect(viewer()).toBeVisible();
  await expect(viewer()).toContainText('no-exif.png');

  const image = viewer().getByRole('img', { name: /^no-exif\.png/ });
  await expect(image).toHaveAttribute('src', /\/preview$/);
  await expect.poll(() => image.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBeGreaterThan(0);

  const position = await viewer().locator('.title').innerText();
  await page.keyboard.press('ArrowRight');
  await expect(viewer().locator('.title')).not.toHaveText(position);
  await page.keyboard.press('ArrowLeft');
  await expect(viewer()).toContainText('no-exif.png');

  await viewer().getByRole('button', { name: 'Zoom in' }).click();
  await expect(viewer()).toContainText('150 %');
  await page.keyboard.press('0');
  await expect(viewer()).toContainText('100 %');

  await page.keyboard.press('Escape');
  await expect(viewer()).toBeHidden();
  // Focus returns to the grid, and the item stays selected.
  await expect(grid().getByRole('option', { name: /^no-exif\.png/ })).toHaveAttribute('aria-selected', 'true');
});

test('a video plays from the original with byte ranges', async () => {
  await grid().getByRole('option', { name: /^video-rot90\.mp4/ }).click();
  await page.keyboard.press('Enter');
  const video = viewer().locator('video');
  await expect(video).toHaveAttribute('src', /\/video$/);

  const src = new URL((await video.getAttribute('src'))!, page.url()).href;
  const ranged = await page.request.get(src, { headers: { Range: 'bytes=0-99' } });
  expect(ranged.status()).toBe(206);
  expect(ranged.headers()['content-range']).toMatch(/^bytes 0-99\/\d+$/);
  expect((await ranged.body()).length).toBe(100);
  const outside = await page.request.get(src, { headers: { Range: 'bytes=999999999-' } });
  expect(outside.status()).toBe(416);

  await viewer().getByRole('button', { name: 'Close viewer' }).click();
  await expect(viewer()).toBeHidden();
});

test('two selected media open side by side', async () => {
  await grid().getByRole('option', { name: /^no-exif\.png/ }).click();
  await grid()
    .getByRole('option', { name: /^photo\.avif/ })
    .click({ modifiers: [process.platform === 'darwin' ? 'Meta' : 'Control'] });
  await page.keyboard.press('Enter');
  await expect(viewer()).toContainText('Compare');
  await expect(viewer().locator('figure')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(viewer()).toBeHidden();
});

test('a photo is not served as a video', async () => {
  const thumb = await grid().getByRole('option', { name: /^no-exif\.png/ }).locator('img').first().getAttribute('src');
  const response = await page.request.get(new URL(thumb!.replace(/\/thumbnail$/, '/video'), page.url()).href);
  expect(response.status()).toBe(422);
});

test('originals are untouched', () => {
  expect(snapshot(server.media)).toEqual(before);
});
