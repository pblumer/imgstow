// Photo editor (EDIT-01, M2 gate: original hash identical, undo/redo,
// recipe restart, real rendering). Every change is a saved revision; the
// original stays byte-identical.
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
const editor = () => page.getByRole('dialog', { name: `Edit ${NAME}` });
const result = () => editor().getByRole('img', { name: `${NAME}, edited` });
const revision = () => editor().getByText(/^Revision \d+ of \d+$/);
const field = (name: string) => editor().getByRole('spinbutton', { name: `${name} value` });

async function openEditor() {
  await page
    .locator('[role="listbox"][aria-multiselectable="true"]')
    .getByRole('option', { name: new RegExp(`^${NAME.replace('.', '\\.')}`) })
    .dblclick();
  await page.getByRole('dialog', { name: 'Viewer' }).getByRole('button', { name: 'Edit' }).click();
  await expect(editor()).toBeVisible();
  await expect.poll(() => result().evaluate((img: HTMLImageElement) => img.naturalWidth)).toBeGreaterThan(0);
}

/** Size of the rendered preview once a new one has arrived. */
async function renderedSize(previous?: string): Promise<{ w: number; h: number; src: string }> {
  await expect(editor().getByRole('status')).toHaveCount(0);
  if (previous) await expect(result()).not.toHaveAttribute('src', previous);
  await expect.poll(() => result().evaluate((img: HTMLImageElement) => img.complete && img.naturalWidth)).toBeTruthy();
  return result().evaluate((img: HTMLImageElement) => ({ w: img.naturalWidth, h: img.naturalHeight, src: img.src }));
}

test('sliders save revisions; undo and redo move through them', async () => {
  await openEditor();
  await expect(editor().getByRole('combobox', { name: 'Variant' })).toHaveValue('');
  const plain = await renderedSize();
  // Orientation 6: the stored landscape pixels display as portrait.
  expect(plain.h).toBeGreaterThan(plain.w);

  await field('Exposure').fill('1');
  await field('Exposure').press('Tab');
  await expect(revision()).toHaveText('Revision 1 of 1');
  await renderedSize(plain.src);
  await field('Contrast').fill('20');
  await field('Contrast').press('Tab');
  await expect(revision()).toHaveText('Revision 2 of 2');

  await editor().getByRole('button', { name: 'Undo' }).click();
  await expect(revision()).toHaveText('Revision 1 of 2');
  await expect(field('Contrast')).toHaveValue('0');
  await page.keyboard.press('Control+z');
  await expect(revision()).toHaveText('Revision 0 of 2');
  await expect(field('Exposure')).toHaveValue('0.00');
  await editor().getByRole('button', { name: 'Redo' }).click();
  await expect(revision()).toHaveText('Revision 1 of 2');
  await expect(field('Exposure')).toHaveValue('1.00');
});

test('the history survives a restart of the page', async () => {
  await page.reload();
  await openEditor();
  await expect(revision()).toHaveText('Revision 1 of 2');
  await expect(field('Exposure')).toHaveValue('1.00');
  await expect(editor().getByRole('button', { name: 'Redo' })).toBeEnabled();
});

test('rotating drops the redo branch; black and white and a square crop render', async () => {
  const start = await renderedSize();
  await editor().getByRole('button', { name: 'Rotate right' }).click();
  await expect(revision()).toHaveText('Revision 2 of 2');
  const turned = await renderedSize(start.src);
  expect(turned.w).toBeGreaterThan(turned.h);

  await editor().getByRole('checkbox', { name: 'Black and white' }).check();
  await expect(revision()).toHaveText('Revision 3 of 3');
  const grey = await renderedSize(turned.src);
  const spread = await result().evaluate((img: HTMLImageElement) => {
    const c = document.createElement('canvas');
    c.width = img.naturalWidth;
    c.height = img.naturalHeight;
    const ctx = c.getContext('2d')!;
    ctx.drawImage(img, 0, 0);
    const d = ctx.getImageData(0, 0, c.width, c.height).data;
    let worst = 0;
    for (let i = 0; i < d.length; i += 4) worst = Math.max(worst, Math.abs(d[i]! - d[i + 1]!), Math.abs(d[i + 1]! - d[i + 2]!));
    return worst;
  });
  expect(spread).toBeLessThanOrEqual(8);

  await editor().getByRole('button', { name: 'Crop' }).click();
  await editor().getByRole('combobox', { name: 'Aspect ratio' }).selectOption('1:1');
  await editor().getByRole('button', { name: 'Apply crop' }).click();
  await expect(revision()).toHaveText('Revision 4 of 4');
  // Crop mode renders the uncropped frame first: wait for the cropped one.
  await renderedSize(grey.src);
  await expect
    .poll(async () => {
      const square = await renderedSize();
      return Math.abs(square.w - square.h);
    })
    .toBeLessThanOrEqual(1);

  await editor().getByRole('button', { name: 'Before' }).click();
  await expect(editor().getByRole('img', { name: `${NAME}, original` })).toBeVisible();
  await editor().getByRole('button', { name: 'Before' }).click();
  await expect(result()).toBeVisible();
});

test('variants are separate edits; the smart album sees the edit', async () => {
  await editor().getByRole('button', { name: 'New variant' }).click();
  await expect(editor().getByRole('combobox', { name: 'Variant' })).toContainText('Variant 2');
  await editor().getByRole('button', { name: 'Delete variant' }).click();
  await editor().getByRole('button', { name: 'Delete for good?' }).click();
  await expect(editor().getByRole('combobox', { name: 'Variant' }).locator('option')).toHaveCount(1);

  const library = await page.evaluate(async () => (await (await fetch('/api/v1/libraries')).json())[0].id);
  const count = await page.evaluate(async (id) => {
    const r = await fetch(`/api/v1/libraries/${id}/smart-albums/preview`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Imgstow-Request': '1' },
      body: JSON.stringify({ edited: true }),
    });
    return (await r.json()).count;
  }, library);
  expect(count).toBe(1);

  await page.keyboard.press('Escape');
  await expect(editor()).toBeHidden();
  await expect(page.getByRole('dialog', { name: 'Viewer' })).toBeVisible();
  await page.keyboard.press('Escape');
});

test('originals are untouched', () => {
  expect(snapshot(server.media)).toEqual(before);
});
