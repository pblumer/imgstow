// Two people in one library at the same time (DEP-02, API-02, ADR 0060):
// Ben sees Anna's changes without reloading, a change he makes on an older
// state is reported as a conflict instead of overwriting hers, and when Anna
// makes him a viewer his window follows at once.
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, signIn, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let anna: Page;
let ben: Page;

const details = (page: Page) => page.getByRole('complementary', { name: 'Details' });
const flag = (page: Page, name: string) =>
  details(page).getByRole('group', { name: 'Pick or reject' }).getByRole('button', { name, exact: true });

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  anna = await (await browser.newContext()).newPage();
  ben = await (await browser.newContext()).newPage();
});

test.afterAll(async () => {
  await anna.context().close();
  await ben.context().close();
  await server.stop();
});

async function api(page: Page, method: 'POST' | 'PUT', path: string, data: unknown) {
  const response = await page.request.fetch(`${server.url}/api/v1${path}`, {
    method,
    headers: { 'X-Imgstow-Request': '1' },
    data,
  });
  expect(response.ok(), await response.text()).toBe(true);
  return response;
}

test('Ben sees what Anna changes without reloading', async () => {
  await setUpLibrary(anna, server);
  await api(anna, 'POST', '/users', { username: 'ben', display_name: 'Ben', password: 'ben e2e password' });
  const [library] = (await (await anna.request.get(`${server.url}/api/v1/libraries`)).json()) as { id: string }[];
  await api(anna, 'PUT', `/libraries/${library!.id}/members`, { username: 'ben', role: 'editor' });

  await ben.goto(server.url);
  await signIn(ben, 'ben', 'ben e2e password');
  await expect(count(ben)).toHaveText('8 items', { timeout: 30_000 });
  await ben.getByRole('option', { name: /^photo\.avif/ }).click();
  await anna.getByRole('option', { name: /^photo\.avif/ }).click();
  await expect(flag(ben, 'Pick')).toHaveAttribute('aria-pressed', 'false');

  await flag(anna, 'Pick').click();
  await expect(flag(anna, 'Pick')).toHaveAttribute('aria-pressed', 'true');
  await expect(flag(ben, 'Pick')).toHaveAttribute('aria-pressed', 'true');
});

test('a change on an older state is a conflict, not an overwrite', async () => {
  // Ben stops hearing of changes (as with a slow connection) …
  await ben.route('**/api/v1/libraries/*/events', (route) => route.abort());
  await ben.reload();
  await expect(count(ben)).toHaveText('8 items', { timeout: 30_000 });
  await ben.getByRole('option', { name: /^photo\.avif/ }).click();
  await expect(flag(ben, 'Pick')).toHaveAttribute('aria-pressed', 'true');
  // … while Anna rejects the photo.
  await flag(anna, 'Reject').click();
  await expect(flag(anna, 'Reject')).toHaveAttribute('aria-pressed', 'true');

  // Ben, on what he saw, takes the flag away: refused, Anna's flag stays.
  await flag(ben, 'None').click();
  const conflict = ben.getByRole('dialog', { name: 'Changed elsewhere' });
  await expect(conflict).toContainText('1 medium was changed elsewhere in the meantime');
  await conflict.getByRole('button', { name: 'Keep as is' }).click();
  await expect(flag(ben, 'Reject')).toHaveAttribute('aria-pressed', 'true');
  await anna.reload();
  await expect(count(anna)).toHaveText('8 items', { timeout: 30_000 });
  await anna.getByRole('option', { name: /^photo\.avif/ }).click();
  await expect(flag(anna, 'Reject')).toHaveAttribute('aria-pressed', 'true');
  await ben.unroute('**/api/v1/libraries/*/events');
});

test('when Anna makes Ben a viewer, his window follows', async () => {
  await ben.reload();
  await expect(count(ben)).toHaveText('8 items', { timeout: 30_000 });
  await expect(ben.getByRole('banner')).toContainText('Editor');
  await ben.getByRole('option', { name: /^photo\.avif/ }).click();
  await expect(flag(ben, 'Pick')).toBeEnabled();

  const [library] = (await (await anna.request.get(`${server.url}/api/v1/libraries`)).json()) as { id: string }[];
  await api(anna, 'PUT', `/libraries/${library!.id}/members`, { username: 'ben', role: 'viewer' });
  await expect(ben.getByRole('banner')).toContainText('Viewer');
  await expect(flag(ben, 'Pick')).toBeDisabled();
});
