// Rating, favourite, tags, albums, filters and smart albums (QA-04: search,
// album, rating). Everything is catalog data; originals stay untouched.
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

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

const details = () => page.getByRole('complementary', { name: 'Details' });

test('rating, favourite and a tag are saved', async () => {
  await page.getByRole('option', { name: /^no-exif\.png/ }).click();
  await details().getByRole('button', { name: '4 stars' }).click();
  await details().getByRole('button', { name: 'Favourite' }).click();
  await expect(details().getByRole('button', { name: 'Favourite' })).toHaveAttribute('aria-pressed', 'true');
  await details().getByRole('combobox', { name: 'Add tag' }).fill('Holiday/Rome');
  await details().getByRole('button', { name: 'Add tag' }).click();
  await expect(details()).toContainText('Holiday/Rome');

  // Survives a reload: it is stored, not just shown.
  await page.reload();
  await page.getByRole('option', { name: /^no-exif\.png/ }).click();
  await expect(details().getByRole('button', { name: 'Favourite' })).toHaveAttribute('aria-pressed', 'true');
});

test('filters narrow the view', async () => {
  await page.getByRole('combobox', { name: 'Rating' }).selectOption('3');
  await expect(count(page)).toHaveText('1 item');
  await page.getByRole('combobox', { name: 'Rating' }).selectOption('0');
  await page.getByRole('combobox', { name: 'Show' }).selectOption('videos');
  await expect(count(page)).toHaveText('1 item');
  await page.getByRole('combobox', { name: 'Show' }).selectOption('all');
  await expect(count(page)).toHaveText('8 items');

  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: /^Favourites/ }).click();
  await expect(count(page)).toHaveText('1 item');
  await nav.getByRole('button', { name: /^Holiday/ }).click();
  await expect(count(page)).toHaveText('1 item');
  await nav.getByRole('button', { name: /^All media/ }).click();
  await expect(count(page)).toHaveText('8 items');
});

test('an album is created and filled', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'New album', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'New album' });
  await dialog.getByRole('textbox', { name: 'Name' }).fill('Best of');
  await dialog.getByRole('button', { name: 'Create' }).click();
  // A new album opens at once, empty.
  await expect(count(page)).toHaveText('0 items');

  await nav.getByRole('button', { name: /^All media/ }).click();
  await page.getByRole('option', { name: /^photo\.avif/ }).click();
  await details().getByRole('combobox', { name: 'Add to album' }).selectOption({ label: 'Best of' });
  await details().getByRole('button', { name: 'Add to album' }).click();
  await nav.getByRole('button', { name: /^Best of/ }).click();
  await expect(count(page)).toHaveText('1 item');
  await expect(page.getByRole('option', { name: /^photo\.avif/ })).toBeVisible();
});

test('an album keeps its own order and a cover', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'New album', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'New album' });
  await dialog.getByRole('textbox', { name: 'Name' }).fill('Picks');
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(count(page)).toHaveText('0 items');
  await nav.getByRole('button', { name: /^All media/ }).click();
  for (const name of [/^photo\.avif/, /^no-exif\.png/]) {
    await page.getByRole('option', { name }).click();
    await details().getByRole('combobox', { name: 'Add to album' }).selectOption({ label: 'Picks' });
    await details().getByRole('button', { name: 'Add to album' }).click();
  }
  await nav.getByRole('button', { name: /^Picks/ }).click();
  await expect(count(page)).toHaveText('2 items');
  // Albums show their own order (as added) without sections.
  await expect(page.getByRole('combobox', { name: 'Sort' })).toHaveValue('manual');
  await expect(page.getByRole('combobox', { name: 'Group by' })).toBeDisabled();
  const options = page.getByRole('listbox', { name: /^Media/ }).getByRole('option');
  await expect(options.first()).toHaveAccessibleName(/^photo\.avif/);

  // Move with a button, then back by drag and drop.
  await page.getByRole('option', { name: /^no-exif\.png/ }).click();
  await details().getByRole('button', { name: 'Move to the beginning' }).click();
  await expect(options.first()).toHaveAccessibleName(/^no-exif\.png/);
  // Stored: still so after leaving the album and coming back.
  await nav.getByRole('button', { name: /^All media/ }).click();
  await nav.getByRole('button', { name: /^Picks/ }).click();
  await expect(count(page)).toHaveText('2 items');
  await expect(options.first()).toHaveAccessibleName(/^no-exif\.png/);
  await page.getByRole('option', { name: /^photo\.avif/ }).dragTo(page.getByRole('option', { name: /^no-exif\.png/ }));
  await expect(options.first()).toHaveAccessibleName(/^photo\.avif/);

  // The cover: first medium by default, or the one chosen.
  await page.getByRole('option', { name: /^no-exif\.png/ }).click();
  await details().getByRole('button', { name: 'Use as album cover' }).click();
  await expect(details().getByText('Album cover', { exact: true })).toBeVisible();
  await expect(nav.getByRole('button', { name: /^Picks/ }).locator('img.cover')).toHaveCount(1);

  // Sorting by date is still possible, and remembered for albums.
  await page.getByRole('combobox', { name: 'Sort' }).selectOption('newest');
  await expect(page.getByRole('combobox', { name: 'Group by' })).toBeEnabled();
  await expect(details().getByRole('button', { name: 'Move to the beginning' })).toHaveCount(0);
  await page.getByRole('combobox', { name: 'Sort' }).selectOption('manual');
});

test('a smart album follows its rule', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: 'New smart album' }).click();
  const dialog = page.getByRole('dialog', { name: 'New smart album' });
  await dialog.getByRole('textbox', { name: 'Name' }).fill('Only videos');
  await dialog.getByRole('combobox', { name: 'Media type' }).selectOption('videos');
  await dialog.getByRole('button', { name: 'Create' }).click();
  await nav.getByRole('button', { name: /^Only videos/ }).click();
  await expect(count(page)).toHaveText('1 item');
});

test('the search finds files, folders, tags and albums, combined with filters', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: /^All media/ }).click();
  const search = page.getByRole('searchbox', { name: 'Search' });
  // Folder name (2024/Rome, two files) and the tag Holiday/Rome; any case.
  await search.fill('rome');
  await expect(count(page)).toHaveText('3 items');
  // A tag set earlier, and an album name.
  await search.fill('holiday');
  await expect(count(page)).toHaveText('1 item');
  await search.fill('best of');
  await expect(count(page)).toHaveText('1 item');
  await expect(page.getByRole('option', { name: /^photo\.avif/ })).toBeVisible();
  // Every word must match; combined with the kind filter.
  await search.fill('2024 mp4');
  await expect(count(page)).toHaveText('0 items');
  await page.getByRole('button', { name: 'Clear filters' }).click();
  await expect(search).toHaveValue('');
  await expect(count(page)).toHaveText('8 items');
  await search.fill('mp4');
  await page.getByRole('combobox', { name: 'Show' }).selectOption('photos');
  await expect(count(page)).toHaveText('0 items');
  await page.getByRole('combobox', { name: 'Show' }).selectOption('all');
  await expect(count(page)).toHaveText('1 item');
  // Esc clears the search.
  await search.press('Escape');
  await expect(count(page)).toHaveText('8 items');
});

test('the list view shows one medium per row and is remembered', async () => {
  const nav = page.getByRole('navigation', { name: 'Library navigation' });
  await nav.getByRole('button', { name: /^All media/ }).click();
  await page.getByRole('button', { name: 'List' }).click();
  await expect(page.getByRole('button', { name: 'List' })).toHaveAttribute('aria-pressed', 'true');
  const row = page.getByRole('option', { name: /^photo\.avif/ });
  await expect(row).toContainText('photo.avif');
  await expect(row).toContainText('AVIF');
  // Selection and keys work as in the grid.
  await row.click();
  await expect(details()).toContainText('photo.avif');
  await page.getByRole('listbox', { name: /^Media/ }).press('ArrowDown');
  await expect(details()).not.toContainText('photo.avif');
  await page.reload();
  await expect(page.getByRole('button', { name: 'List' })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Grid' }).click();
  await expect(page.getByRole('button', { name: 'Grid' })).toHaveAttribute('aria-pressed', 'true');
});

test('originals are never changed', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
