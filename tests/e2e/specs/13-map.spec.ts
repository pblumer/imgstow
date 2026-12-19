// Map view (LIB-02.6, ADR 0040). Offline by default: nothing is requested
// outside imgstow. A marker opens its place as a timeline. Tiles come from a
// provider only after the user chose it (and the page was reloaded); here the
// provider is answered by the test, nothing goes to the internet.
import { expect, test, type Page, type Request } from '@playwright/test';
import { count, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
const outside: string[] = [];
const tiles: Request[] = [];
// A 1×1 PNG for every tile.
const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==',
  'base64',
);

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await browser.newPage();
  page.on('request', (r) => {
    const url = new URL(r.url());
    if (url.hostname !== '127.0.0.1' && url.protocol !== 'data:' && url.protocol !== 'blob:') outside.push(r.url());
  });
  await page.route('https://wmts.geo.admin.ch/**', async (route) => {
    tiles.push(route.request());
    await route.fulfill({ status: 200, contentType: 'image/png', body: PNG });
  });
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

const nav = () => page.getByRole('navigation', { name: 'Library navigation' });
const map = () => page.getByRole('application', { name: 'Map of the media with a position' });

test('the map shows the media with a position, offline', async () => {
  await nav().getByRole('button', { name: 'Map' }).click();
  await expect(map()).toBeVisible();
  // Zurich (the rotated photo and its copies) and the south-west photo with
  // its copy; the others have no position.
  await expect(page.getByText('5 media with a position · 3 without')).toBeVisible();
  await expect(map().getByRole('button', { name: /^3 media near 47\.3/ })).toBeVisible();
  await expect(map().getByRole('button', { name: /^2 media near -33\.8/ })).toBeVisible();
  await expect(map().locator('svg.outline path')).toHaveCount(1);
  await expect(map()).toContainText('Outline: Natural Earth');
  await expect(page.getByText('Only the outline of the world is shown')).toBeVisible();
  expect(outside).toEqual([]);
});

test('a marker opens its place as a timeline, and back', async () => {
  await map().getByRole('button', { name: /^3 media near 47\.3/ }).click();
  await expect(page.getByRole('heading', { name: 'Place on the map' })).toBeVisible();
  await expect(count(page)).toHaveText('3 items');
  await expect(page.getByRole('option', { name: /^exif-full-rot6\.jpg/ })).toBeVisible();
  await page.getByRole('button', { name: 'Back to the map' }).click();
  await expect(map()).toBeVisible();
});

test('the map can be moved and zoomed with the keyboard', async () => {
  const marker = map().getByRole('button', { name: /^3 media near 47\.3/ });
  const before = await marker.boundingBox();
  await map().focus();
  await page.keyboard.press('ArrowRight');
  await expect.poll(async () => (await marker.boundingBox())?.x).toBeLessThan((before?.x ?? 0) - 50);
  await page.getByRole('button', { name: 'Zoom out' }).click();
  await page.keyboard.press('+');
  await expect(marker).toBeVisible();
});

test('tiles come from the chosen provider only, after a reload', async () => {
  await page.getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog', { name: 'Settings' });
  await expect(dialog.getByRole('radio', { name: 'Outline only (offline)' })).toBeChecked();
  await dialog.getByRole('radio', { name: 'swisstopo (Switzerland)' }).check();
  await expect(dialog.getByText('Saved. The map loads it once the page is reloaded.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Reload the page' }).click();

  await nav().getByRole('button', { name: 'Map' }).click();
  await expect(map()).toContainText('© swisstopo');
  await expect.poll(() => tiles.length).toBeGreaterThan(0);
  expect(tiles.every((r) => r.url().startsWith('https://wmts.geo.admin.ch/1.0.0/ch.swisstopo.pixelkarte-farbe/'))).toBe(true);
  // Only the page's origin is sent along, never the path with the view.
  const referer = await tiles[0]!.headerValue('referer');
  expect(referer === null || /^http:\/\/127\.0\.0\.1:\d+\/$/.test(referer)).toBe(true);
  expect(outside.every((u) => u.startsWith('https://wmts.geo.admin.ch/'))).toBe(true);
  await expect(map().locator('svg.outline')).toHaveCount(0);

  // Back to offline: no more tiles, at once.
  await page.getByRole('button', { name: 'Settings' }).click();
  await dialog.getByRole('radio', { name: 'Outline only (offline)' }).check();
  await expect(dialog.getByText('Saved.', { exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).last().click();
  await expect(map().locator('img.tile')).toHaveCount(0);
  await expect(map().locator('svg.outline path')).toHaveCount(1);
});
