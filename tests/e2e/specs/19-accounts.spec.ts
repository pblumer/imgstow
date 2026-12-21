// Server accounts and library roles (IAM-01.2/.3, ADR 0054/0055): the
// administrator adds an account and lets it into the library as a viewer,
// the new person signs in and changes their password, sees but does not
// change except their own stars and favourite, becomes an editor, wrong passwords are refused, and a disabled
// account is signed out at once.
import { expect, test, type Browser, type Page } from '@playwright/test';
import { ADMIN, count, setUpLibrary, signIn, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let anna: Page;
let ben: Page;

async function freshPage(browser: Browser): Promise<Page> {
  // Each person in a browser of their own (cookies are not shared).
  const context = await browser.newContext();
  return context.newPage();
}

async function openSettings(page: Page) {
  await page.getByRole('button', { name: 'Settings' }).click();
  return page.getByRole('dialog', { name: 'Settings' });
}

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  anna = await freshPage(browser);
  ben = await freshPage(browser);
});

test.afterAll(async () => {
  await anna.context().close();
  await ben.context().close();
  await server.stop();
});

test('the administrator adds an account for Ben', async () => {
  await setUpLibrary(anna, server);
  const settings = await openSettings(anna);
  await settings.getByText('Accounts', { exact: true }).click();
  const addAccount = settings.getByRole('form', { name: 'Add account' });
  await addAccount.getByLabel('Name', { exact: true }).fill('Ben');
  await addAccount.getByLabel('User name').fill('ben');
  await addAccount.getByLabel('Password', { exact: true }).fill('ben first password');
  await settings.getByRole('button', { name: 'Add account' }).click();
  const list = settings.getByRole('list', { name: 'Accounts' });
  await expect(list).toContainText('Ben');
  await expect(list).toContainText('Anna');
  // Ben sees nothing of the library until Anna lets him in.
  await settings.getByText('People in this library').click();
  const addPerson = settings.getByRole('form', { name: 'Add person' });
  await addPerson.getByLabel('User name').fill('ben');
  await addPerson.getByLabel('Role').selectOption('viewer');
  await settings.getByRole('button', { name: 'Add person' }).click();
  const people = settings.getByRole('list', { name: 'People in this library' });
  await expect(people.getByRole('listitem').filter({ hasText: 'Ben' })).toBeVisible();
  await settings.getByRole('button', { name: 'Close' }).click();
});

test('a wrong password is refused, the right one opens the library', async () => {
  await ben.goto(server.url);
  await signIn(ben, 'ben', 'not the password at all');
  await expect(ben.getByRole('alert')).toContainText('The user name or password is not right.');
  await ben.getByLabel('Password').fill('ben first password');
  await ben.getByRole('button', { name: 'Sign in' }).click();
  await expect(count(ben)).toHaveText('8 items', { timeout: 30_000 });
  await expect(ben.getByRole('banner')).toContainText('Ben');
  await expect(ben.getByRole('banner')).toContainText('Viewer');
});

test('a viewer looks but does not change, an editor may', async () => {
  await expect(ben.getByRole('button', { name: 'Import…' })).toHaveCount(0);
  await expect(ben.getByRole('button', { name: 'Add folder' })).toHaveCount(0);
  await expect(ben.getByRole('button', { name: 'New album' })).toHaveCount(0);

  // A viewer's stars and favourite are their own (ADR 0056); flags are not.
  const benDetails = ben.getByRole('complementary', { name: 'Details' });
  await ben.getByRole('option', { name: /^no-exif\.png/ }).click();
  await benDetails.getByRole('button', { name: '4 stars' }).click();
  await benDetails.getByRole('button', { name: 'Favourite' }).click();
  await expect(benDetails.getByRole('button', { name: 'Favourite' })).toHaveAttribute('aria-pressed', 'true');
  await expect(benDetails.getByRole('button', { name: 'Pick' })).toBeDisabled();
  await ben.reload();
  await ben.getByRole('option', { name: /^no-exif\.png/ }).click();
  await expect(benDetails.getByRole('button', { name: 'Favourite' })).toHaveAttribute('aria-pressed', 'true');
  const annaDetails = anna.getByRole('complementary', { name: 'Details' });
  await anna.reload();
  await anna.getByRole('option', { name: /^no-exif\.png/ }).click();
  await expect(annaDetails.getByRole('button', { name: 'Favourite' })).toHaveAttribute('aria-pressed', 'false');
  await expect(annaDetails.getByRole('button', { name: '4 stars' })).toHaveAttribute('aria-pressed', 'false');

  const settings = await openSettings(anna);
  await settings.getByText('People in this library').click();
  const people = settings.getByRole('list', { name: 'People in this library' });
  await people
    .getByRole('listitem')
    .filter({ hasText: 'Ben' })
    .getByLabel('Role')
    .selectOption('editor');
  await settings.getByRole('button', { name: 'Close' }).click();

  await ben.reload();
  await expect(count(ben)).toHaveText('8 items', { timeout: 30_000 });
  await expect(ben.getByRole('banner')).toContainText('Editor');
  await expect(ben.getByRole('button', { name: 'Import…' })).toBeVisible();
  await expect(ben.getByRole('button', { name: 'New album' })).toBeVisible();
  // Storage stays with the library's administrators.
  await expect(ben.getByRole('button', { name: 'Add folder' })).toHaveCount(0);
});

test('Ben changes his password and does not manage accounts', async () => {
  const settings = await openSettings(ben);
  await expect(settings.getByText('Accounts', { exact: true })).toHaveCount(0);
  await settings.getByText('Account', { exact: true }).click();
  await settings.getByLabel('Current password').fill('ben first password');
  await settings.getByLabel('New password', { exact: true }).fill('ben second password');
  await settings.getByLabel('Repeat the new password').fill('ben second password');
  await settings.getByRole('button', { name: 'Change password' }).click();
  await expect(settings.getByRole('status')).toContainText('Password changed');
  await expect(settings.getByText('This browser')).toBeVisible();
  await settings.getByRole('button', { name: 'Close' }).click();
});

test('a disabled account is signed out at once', async () => {
  const settings = await openSettings(anna);
  await settings.getByText('Accounts', { exact: true }).click();
  const list = settings.getByRole('list', { name: 'Accounts' });
  await list.getByRole('listitem').filter({ hasText: 'Ben' }).getByRole('button', { name: 'Disable' }).click();
  await expect(list).toContainText('disabled');
  await settings.getByRole('button', { name: 'Close' }).click();
  // Ben's next request finds no session.
  await ben.reload();
  await expect(ben.getByRole('heading', { name: 'Sign in' })).toBeVisible();
  await signIn(ben, 'ben', 'ben second password');
  await expect(ben.getByRole('alert')).toContainText('The user name or password is not right.');
});

test('signing out and in again keeps the administrator', async () => {
  await anna.getByRole('button', { name: 'Sign out' }).click();
  await signIn(anna, ADMIN.username, ADMIN.password);
  await expect(count(anna)).toHaveText('8 items', { timeout: 30_000 });
});
