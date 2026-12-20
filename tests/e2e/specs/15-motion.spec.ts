// Live Photos and Motion Photos (MED-01.3, ADR 0045): the photo and short
// video of a Live Photo are one medium in the grid, and both kinds play their
// motion over the photo in the viewer. Files in the folder stay untouched.
import { cpSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { count, setUpLibrary, snapshot, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });

let server: Server;
let page: Page;
let before: Record<string, string>;

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await browser.newPage();
  await setUpLibrary(page, server);
  const fixtures = fileURLToPath(new URL('../../fixtures/media/', import.meta.url));
  mkdirSync(join(server.media, 'Moments'));
  cpSync(join(fixtures, 'live-photo.jpg'), join(server.media, 'Moments', 'IMG_0042.JPG'));
  cpSync(join(fixtures, 'live-photo.mov'), join(server.media, 'Moments', 'IMG_0042.MOV'));
  cpSync(join(fixtures, 'motion-photo.jpg'), join(server.media, 'Moments', 'PXL_0001.MP.jpg'));
  before = snapshot(server.media);
  await page.getByRole('navigation', { name: 'Library navigation' }).getByRole('button', { name: 'Scan media again' }).click();
  // Eight media of the base library, the Live Photo as one, the Motion Photo.
  await expect(count(page)).toHaveText('10 items', { timeout: 30_000 });
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

const viewer = () => page.getByRole('dialog', { name: 'Viewer' });
const grid = () => page.locator('[role="listbox"][aria-multiselectable="true"]');

test('a Live Photo is one medium in the grid', async () => {
  const live = grid().getByRole('option', { name: /^IMG_0042\.JPG/ });
  await expect(live).toHaveAccessibleName(/Live Photo/);
  await expect(grid().getByRole('option', { name: /^IMG_0042\.MOV/ })).toHaveCount(0);
  await expect(grid().getByRole('option', { name: /^PXL_0001\.MP\.jpg/ })).toHaveAccessibleName(/Motion Photo/);
});

test('the Live Photo plays its video over the photo', async () => {
  await grid().getByRole('option', { name: /^IMG_0042\.JPG/ }).dblclick();
  await expect(viewer()).toBeVisible();
  await expect(viewer().locator('img.high')).toBeVisible();
  await viewer().getByRole('button', { name: 'Play motion' }).click();
  const video = viewer().locator('video');
  await expect(video).toHaveAttribute('data-playback', 'original');
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.readyState), { timeout: 15_000 }).toBeGreaterThan(1);
  expect(await video.evaluate((v: HTMLVideoElement) => Math.round(v.duration))).toBe(2);
  await viewer().getByRole('button', { name: 'Stop motion' }).click();
  await expect(video).toHaveCount(0);
  await expect(viewer().locator('img.high')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(viewer()).toBeHidden();
});

test('a Motion Photo plays the video inside the JPEG (key m)', async () => {
  await grid().getByRole('option', { name: /^PXL_0001\.MP\.jpg/ }).dblclick();
  await expect(viewer()).toBeVisible();
  await page.keyboard.press('m');
  const video = viewer().locator('video[data-motion="embedded"]');
  await expect(video).toBeVisible();
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.readyState), { timeout: 15_000 }).toBeGreaterThan(1);
  expect(await video.evaluate((v: HTMLVideoElement) => Math.round(v.duration))).toBe(1);
  // It ends by itself and the photo is shown again.
  await expect(video).toHaveCount(0, { timeout: 10_000 });
  await expect(viewer().locator('img.high')).toBeVisible();
  await page.keyboard.press('Escape');
});

test('originals are untouched', () => {
  expect(snapshot(server.media)).toEqual(before);
});
