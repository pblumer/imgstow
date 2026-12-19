// Edit presets (EDIT-01, ADR 0037): a look is saved in the editor, shared as a
// JSON file and imported again, then applied to the whole selection as a job.
// Every photo keeps its own crop and rotation and can be undone on its own;
// the originals stay byte-identical.
import { readFileSync, writeFileSync } from 'node:fs';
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
const OTHER = 'no-exif.png';
const grid = () => page.locator('[role="listbox"][aria-multiselectable="true"]');
const tile = (name: string) => grid().getByRole('option', { name: new RegExp(`^${name.replace('.', '\\.')}`) });
const editor = (name: string) => page.getByRole('dialog', { name: `Edit ${name}` });
const presets = (name: string) => editor(name).getByRole('combobox', { name: 'Presets' });

async function openEditor(name: string) {
  await tile(name).dblclick();
  await page.getByRole('dialog', { name: 'Viewer' }).getByRole('button', { name: 'Edit' }).click();
  await expect(editor(name)).toBeVisible();
}

async function closeEditor(name: string) {
  await page.keyboard.press('Escape');
  await expect(editor(name)).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Viewer' })).toBeHidden();
}

test('the editor saves a look as a preset and shares it as a file', async () => {
  await openEditor(NAME);
  await expect(presets(NAME)).toContainText('No presets yet');
  // A crop-free look: black and white, then a quarter turn that stays with the photo.
  await editor(NAME).getByRole('checkbox', { name: 'Black and white' }).check();
  await editor(NAME).getByRole('button', { name: 'Rotate right' }).click();
  await expect(editor(NAME).getByText('Revision 2 of 2')).toBeVisible();

  await editor(NAME).getByRole('button', { name: 'Save as preset…' }).click();
  await editor(NAME).getByRole('textbox', { name: 'Preset name' }).fill('Mono');
  await editor(NAME).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('Preset «Mono» saved')).toBeVisible();
  await expect(presets(NAME).locator('option:checked')).toHaveText('Mono');

  const [download] = await Promise.all([
    page.waitForEvent('download'),
    editor(NAME).getByRole('button', { name: 'Export', exact: true }).click(),
  ]);
  expect(download.suggestedFilename()).toBe('Mono.imgstow-preset.json');
  const file = JSON.parse(readFileSync((await download.path())!, 'utf8'));
  expect(file.format).toBe('imgstow.edit-preset');
  expect(file.name).toBe('Mono');
  expect(file.recipe.color.black_and_white).toBe(true);
  // Geometry is not part of a preset.
  expect(file.recipe.geometry.quarter_turns).toBe(0);

  // A changed copy is imported; its taken name gets a number.
  file.recipe.color.temperature = 40;
  const copy = join(server.root, 'mono.json');
  writeFileSync(copy, JSON.stringify(file));
  await editor(NAME).getByLabel('Preset file to import').setInputFiles(copy);
  await expect(page.getByText('Preset «Mono 2» imported')).toBeVisible();
  await expect(presets(NAME).locator('option')).toHaveText(['Choose a preset…', 'Mono', 'Mono 2']);
  // A file that is not JSON is refused with a note.
  const junk = join(server.root, 'junk.json');
  writeFileSync(junk, 'not json');
  await editor(NAME).getByLabel('Preset file to import').setInputFiles(junk);
  await expect(page.getByText('«junk.json» is not a preset file')).toBeVisible();

  // Applying a preset in the editor keeps the photo's rotation.
  await presets(NAME).selectOption({ label: 'Mono 2' });
  await editor(NAME).getByRole('button', { name: 'Apply', exact: true }).click();
  await expect(editor(NAME).getByText('Revision 3 of 3')).toBeVisible();
  await expect(editor(NAME).getByRole('spinbutton', { name: 'Temperature value' })).toHaveValue('40');
  await editor(NAME).getByRole('button', { name: 'Undo' }).click();
  await expect(editor(NAME).getByRole('spinbutton', { name: 'Temperature value' })).toHaveValue('0');

  // Delete asks first.
  await editor(NAME).getByRole('button', { name: 'Delete', exact: true }).click();
  await editor(NAME).getByRole('button', { name: 'Delete for good?' }).click();
  await expect(presets(NAME).locator('option')).toHaveText(['Choose a preset…', 'Mono']);
  await closeEditor(NAME);
});

test('a preset is applied to the selection as a job, photo by photo undoable', async () => {
  await grid().getByRole('option').first().click();
  await page.keyboard.press('Control+a');
  await page.getByRole('button', { name: 'Apply preset…' }).click();
  // Eight media, the video left out.
  const dialog = page.getByRole('dialog', { name: 'Apply a preset to 7 photos' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('combobox', { name: 'Presets' })).toHaveValue(/.+/);
  await dialog.getByRole('button', { name: 'Apply', exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole('status', { name: 'Background jobs' })).toContainText('Preset applied to 7 photos', {
    timeout: 30_000,
  });
  await page.keyboard.press('Escape');

  // The grid shows the edit of a photo that had none.
  await expect(tile(OTHER).locator('img')).toHaveAttribute('src', /\/thumbnail\?e=/);
  await openEditor(OTHER);
  await expect(editor(OTHER).getByText('Revision 1 of 1')).toBeVisible();
  await expect(editor(OTHER).getByRole('checkbox', { name: 'Black and white' })).toBeChecked();
  await editor(OTHER).getByRole('button', { name: 'Undo' }).click();
  await expect(editor(OTHER).getByRole('checkbox', { name: 'Black and white' })).not.toBeChecked();
  await closeEditor(OTHER);
  await expect(tile(OTHER).locator('img')).not.toHaveAttribute('src', /\?e=/);
});

test('originals are untouched', async () => {
  expect(snapshot(server.media)).toEqual(before);
});
