// The web app on phones and tablets (UX-08, DEP-04): the sidebar as a
// drawer, filters folded away, a tap opens a medium and a swipe moves on,
// a long press selects for organizing, upload from the phone, details as an
// overlay on a tablet, and touch targets of at least 40px.
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { expect, test, type Browser, type BrowserContext, type Locator, type Page } from '@playwright/test';
import { count, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let phone: BrowserContext;
let page: Page;

async function device(browser: Browser, width: number, height: number): Promise<BrowserContext> {
  return browser.newContext({ viewport: { width, height }, hasTouch: true, isMobile: true });
}

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  phone = await device(browser, 390, 844);
  page = await phone.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  await phone.close();
  await server.stop();
});

const grid = () => page.getByRole('listbox');
const tile = (n: number) => grid().getByRole('option').nth(n);
const viewer = () => page.getByRole('dialog', { name: 'Viewer' });

/** A horizontal swipe with a finger over `target`. */
async function swipe(target: Locator, dx: number) {
  const box = (await target.boundingBox())!;
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  const init = { pointerType: 'touch', isPrimary: true, pointerId: 7, bubbles: true };
  await target.dispatchEvent('pointerdown', { ...init, clientX: x, clientY: y });
  await target.dispatchEvent('pointerup', { ...init, clientX: x + dx, clientY: y + 5 });
}

/** A long press with a finger on `target`. */
async function longPress(target: Locator) {
  const box = (await target.boundingBox())!;
  const at = { clientX: box.x + 20, clientY: box.y + 20 };
  const init = { pointerType: 'touch', isPrimary: true, pointerId: 8, bubbles: true, ...at };
  await target.dispatchEvent('pointerdown', init);
  await page.waitForTimeout(650);
  await target.dispatchEvent('pointerup', init);
}

test('the sidebar is a drawer behind the menu', async () => {
  const sidebar = page.getByRole('navigation', { name: 'Library navigation' });
  await expect(sidebar).toBeHidden();
  const menu = page.getByRole('button', { name: 'Menu' });
  await menu.tap();
  await expect(menu).toHaveAttribute('aria-expanded', 'true');
  await expect(sidebar).toBeVisible();
  await sidebar.getByRole('button', { name: 'Favourites' }).tap();
  await expect(sidebar).toBeHidden();
  await expect(page.locator('.header')).toContainText('Favourites');
  await menu.tap();
  await page.keyboard.press('Escape');
  await expect(sidebar).toBeHidden();
  await menu.tap();
  await sidebar.getByRole('button', { name: 'All media' }).tap();
  await expect(count(page)).toHaveText('8 items');
});

test('filters fold away and show how many are set', async () => {
  const rating = page.getByRole('combobox', { name: 'Rating' });
  await expect(rating).toBeHidden();
  await page.getByRole('button', { name: 'Filters' }).tap();
  await expect(rating).toBeVisible();
  await page.getByRole('combobox', { name: 'Show' }).selectOption('videos');
  await expect(page.getByRole('button', { name: 'Filters (1)' })).toBeVisible();
  await expect(count(page)).toHaveText('1 item');
  await page.getByRole('combobox', { name: 'Show' }).selectOption('all');
  await page.getByRole('button', { name: 'Filters' }).tap();
  await expect(rating).toBeHidden();
  await expect(count(page)).toHaveText('8 items');
});

test('a tap opens a medium, a swipe moves on, the close button is in reach', async () => {
  await tile(0).tap();
  await expect(viewer()).toBeVisible();
  await expect(viewer()).toContainText('1 of 8');
  const stage = viewer().locator('.stage');
  await swipe(stage, -150);
  await expect(viewer()).toContainText('2 of 8');
  await swipe(stage, 150);
  await expect(viewer()).toContainText('1 of 8');
  await swipe(stage, 30);
  await expect(viewer()).toContainText('1 of 8');
  const close = viewer().getByRole('button', { name: 'Close' });
  await expect(close).toBeInViewport();
  await close.tap();
  await expect(viewer()).toBeHidden();
});

test('a long press selects, taps add, and the selection is organized', async () => {
  await longPress(tile(1));
  const bar = page.getByRole('toolbar', { name: 'Selection' });
  await expect(bar).toContainText('1 selected');
  await tile(2).tap();
  await expect(bar).toContainText('2 selected');
  await expect(viewer()).toBeHidden();
  await bar.getByRole('button', { name: 'Organize' }).tap();
  const details = page.getByRole('complementary', { name: 'Details' });
  await expect(details).toBeVisible();
  await expect(details).toContainText('2 selected');
  await details.getByRole('button', { name: '4 stars' }).tap();
  await page.keyboard.press('Escape');
  await expect(details).toBeHidden();
  await bar.getByRole('button', { name: 'Done' }).tap();
  await expect(bar).toBeHidden();
  // Back to opening with a tap.
  await tile(0).tap();
  await expect(viewer()).toBeVisible();
  await page.keyboard.press('Escape');
});

test('photos are uploaded from the phone', async () => {
  const fixtures = fileURLToPath(new URL('../../fixtures/media/', import.meta.url));
  await page.getByRole('button', { name: 'Menu' }).tap();
  await page.getByRole('button', { name: 'Import…' }).tap();
  const dialog = page.getByRole('dialog', { name: 'Import photos and videos' });
  await dialog.locator('#managed-folder').fill(join(server.root, 'Library'));
  await dialog.getByRole('button', { name: 'Set up folder' }).tap();
  await dialog.getByRole('radio', { name: 'Files from this computer' }).check();
  await dialog.locator('input[type="file"]').setInputFiles([join(fixtures, 'iptc-latin1.jpg')]);
  await dialog.getByRole('button', { name: 'Upload and prepare preview' }).tap();
  const start = dialog.getByRole('button', { name: 'Import 1 file' });
  await expect(start).toBeVisible({ timeout: 30_000 });
  await expect(start).toBeInViewport();
  await start.tap();
  await dialog.getByRole('button', { name: 'Close' }).last().tap();
  await expect(count(page)).toHaveText('9 items', { timeout: 30_000 });
});

test('touch targets are at least 40 pixels', async () => {
  const small = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('.icon-button, .button')]
      .filter((el) => el.offsetParent !== null)
      .map((el) => ({ name: el.getAttribute('aria-label') ?? el.textContent?.trim(), box: el.getBoundingClientRect() }))
      .filter(({ box }) => box.height < 40 || box.width < 40)
      .map(({ name, box }) => `${name} ${Math.round(box.width)}x${Math.round(box.height)}`),
  );
  expect(small).toEqual([]);
});

test('on a tablet the details are an overlay, closed at first', async ({ browser }) => {
  const tablet = await device(browser, 820, 1180);
  const tab = await tablet.newPage();
  await tab.goto(server.url);
  await tab.getByLabel('User name').fill('anna');
  await tab.getByLabel('Password').fill('anna e2e password');
  await tab.getByRole('button', { name: 'Sign in' }).tap();
  await expect(tab.getByRole('navigation', { name: 'Library navigation' })).toBeVisible();
  const details = tab.getByRole('complementary', { name: 'Details' });
  await expect(details).toBeHidden();
  await tab.getByRole('button', { name: 'Details' }).tap();
  await expect(details).toBeVisible();
  await tab.keyboard.press('Escape');
  await expect(details).toBeHidden();
  await tablet.close();
});
