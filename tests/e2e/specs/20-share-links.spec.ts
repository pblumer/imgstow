// Share links (IAM-01.4, ADR 0057): the library's administrator shares an
// album; a visitor without an account sees only that album's pictures,
// saves one when allowed, and is refused once the link is revoked.
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let anna: Page;
let visitor: Page;
let address = '';

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  anna = await (await browser.newContext()).newPage();
  visitor = await (await browser.newContext()).newPage();
});

test.afterAll(async () => {
  await anna.context().close();
  await visitor.context().close();
  await server.stop();
});

const details = () => anna.getByRole('complementary', { name: 'Details' });

test('the administrator shares an album', async () => {
  await setUpLibrary(anna, server);
  const nav = anna.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'New album', exact: true }).click();
  const create = anna.getByRole('dialog', { name: 'New album' });
  await create.getByRole('textbox', { name: 'Name' }).fill('Rome');
  await create.getByRole('button', { name: 'Create' }).click();
  await expect(count(anna)).toHaveText('0 items');
  await nav.getByRole('button', { name: /^All media/ }).click();
  await anna.getByRole('option', { name: /^photo\.avif/ }).click();
  await details().getByRole('combobox', { name: 'Add to album' }).selectOption({ label: 'Rome' });
  await details().getByRole('button', { name: 'Add to album' }).click();

  await nav.getByRole('button', { name: 'Edit Rome' }).click();
  const dialog = anna.getByRole('dialog', { name: /Rome|Edit album/ });
  await dialog.getByText('Share links').click();
  await dialog.getByLabel('Allow saving pictures').check();
  await dialog.getByRole('button', { name: 'Create link' }).click();
  const field = dialog.getByLabel('Address of the new link');
  await expect(field).toHaveValue(/#share=[0-9a-f]{64}$/);
  address = await field.inputValue();
  await expect(dialog.getByRole('list', { name: 'Share links' })).toContainText('valid until');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});

test('a visitor sees only the shared album', async () => {
  await visitor.goto(address);
  await expect(visitor.getByRole('heading', { name: 'Rome' })).toBeVisible();
  // The token leaves the address bar at once.
  expect(visitor.url()).not.toContain('share=');
  const grid = visitor.getByRole('list', { name: 'Rome' });
  await expect(grid.getByRole('listitem')).toHaveCount(1);
  await grid.getByRole('button').first().click();
  const viewer = visitor.getByRole('dialog', { name: 'Medium' });
  await expect(viewer.getByRole('img')).toBeVisible();
  const download = viewer.getByRole('link', { name: 'Save picture' });
  await expect(download).toBeVisible();
  const response = await visitor.request.get(await download.getAttribute('href').then((h) => new URL(h!, server.url).href));
  expect(response.status()).toBe(200);
  expect(response.headers()['content-disposition']).toContain('attachment');
  await viewer.getByRole('button', { name: 'Close' }).click();

  // A reload of the tab still shows the album; the rest of the app does not open.
  await visitor.reload();
  await expect(visitor.getByRole('heading', { name: 'Rome' })).toBeVisible();
  const api = await visitor.request.get(`${server.url}/api/v1/libraries`);
  expect(api.status()).toBe(401);
});

test('a revoked link shows nothing any more', async () => {
  const nav = anna.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'Edit Rome' }).click();
  const dialog = anna.getByRole('dialog', { name: /Rome|Edit album/ });
  await dialog.getByText('Share links').click();
  await dialog.getByRole('list', { name: 'Share links' }).getByRole('button', { name: 'Revoke' }).click();
  await expect(dialog.getByRole('list', { name: 'Share links' })).toContainText('revoked');
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  await visitor.reload();
  await expect(visitor.getByRole('alert')).toContainText('not valid');
  await visitor.goto(address);
  await expect(visitor.getByRole('alert')).toContainText('not valid');
});
