// The web UI and its server (API-04, DEP-03, ADR 0059): when the server
// cannot be reached, what is loaded stays visible but nothing can be
// changed until it answers again; a page that does not fit the server's
// API says so instead of failing somewhere.
import { expect, test, type Page } from '@playwright/test';
import { setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await (await browser.newContext()).newPage();
});

test.afterAll(async () => {
  await page.context().close();
  await server.stop();
});

const details = () => page.getByRole('complementary', { name: 'Details' });

test('a lost server makes the app read-only until it is back', async () => {
  await setUpLibrary(page, server);
  await page.getByRole('option', { name: /^photo\.avif/ }).click();
  const stars = details().getByRole('button', { name: '4 stars' });
  await expect(stars).toBeEnabled();
  // Every request sends the API this page was built for.
  const sent = page.waitForRequest((r) => r.url().includes('/api/v1/'));
  await page.reload();
  expect((await sent).headers()['x-imgstow-api']).toMatch(/^1\.\d+$/);
  await page.getByRole('option', { name: /^photo\.avif/ }).click();

  await page.route('**/api/v1/**', (route) => route.abort('connectionrefused'));
  await stars.click();
  await expect(page.getByRole('alert').filter({ hasText: 'The server cannot be reached' })).toBeVisible();
  await expect(stars).toBeDisabled();
  // The photos already loaded stay visible.
  await expect(page.getByRole('option', { name: /^photo\.avif/ })).toBeVisible();

  await page.unroute('**/api/v1/**');
  await expect(page.getByRole('alert').filter({ hasText: 'The server cannot be reached' })).toBeHidden({
    timeout: 15_000,
  });
  await expect(stars).toBeEnabled();
});

test('a page that does not fit the server says so', async () => {
  await page.route('**/api/v1/health', (route) =>
    route.fulfill({
      json: { status: 'ok', version: '9.0.0', api_version: '2', api_versions: ['2'], api_revision: 1 },
    }),
  );
  await page.reload();
  await expect(page.getByRole('alert')).toContainText('does not fit the imgstow server (version 9.0.0)');
  await expect(page.getByRole('button', { name: 'Reload' })).toBeVisible();
  await page.unroute('**/api/v1/health');
  await page.getByRole('button', { name: 'Reload' }).click();
  await expect(page.getByRole('option', { name: /^photo\.avif/ })).toBeVisible();
});
