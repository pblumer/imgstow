// Videos (M3, ADR 0042): container and codecs decide how a video plays. A MOV
// with H.264 plays from the original, an MKV with HEVC is converted on the
// server into a WebM preview that the browser really plays, and a broken
// file says why it cannot be played. Edits are saved as recipes, and an
// export converts the videos with their edits into a new folder (ADR 0044).
// Files in the folder stay untouched.
import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, readdirSync } from 'node:fs';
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
  mkdirSync(join(server.media, 'Clips'));
  for (const name of ['video-h264.mov', 'video-hevc.mkv', 'video-truncated.mov']) {
    cpSync(join(fixtures, name), join(server.media, 'Clips', name));
  }
  before = snapshot(server.media);
  await page.getByRole('navigation', { name: 'Library navigation' }).getByRole('button', { name: 'Scan media again' }).click();
  await expect(count(page)).toHaveText('11 items', { timeout: 30_000 });
});

test.afterAll(async () => {
  await page.close();
  await server.stop();
});

const viewer = () => page.getByRole('dialog', { name: 'Viewer' });
const grid = () => page.locator('[role="listbox"][aria-multiselectable="true"]');
const details = () => page.getByRole('complementary', { name: 'Details' });

async function open(name: RegExp) {
  await grid().getByRole('option', { name }).dblclick();
  await expect(viewer()).toBeVisible();
}

async function close() {
  await page.keyboard.press('Escape');
  await expect(viewer()).toBeHidden();
}

/** Plays a moment of the video in the browser and returns its duration. */
async function played(video: ReturnType<Page['locator']>): Promise<number> {
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.readyState), { timeout: 15_000 }).toBeGreaterThan(1);
  return video.evaluate(async (v: HTMLVideoElement) => {
    v.muted = true;
    await v.play();
    await new Promise((resolve) => setTimeout(resolve, 200));
    v.pause();
    return v.duration;
  });
}

test('the details show how a video is played', async () => {
  await grid().getByRole('option', { name: /^video-hevc\.mkv/ }).click();
  await expect(details()).toContainText('hevc / aac');
  await expect(details()).toContainText('converted preview');
  await grid().getByRole('option', { name: /^video-h264\.mov/ }).click();
  await expect(details()).toContainText('original file');
});

test('a MOV with H.264 plays from the original', async () => {
  await open(/^video-h264\.mov/);
  const video = viewer().locator('video');
  await expect(video).toHaveAttribute('data-playback', 'original');
  await expect(video).toHaveAttribute('src', /\/video$/);
  expect(await played(video)).toBeCloseTo(1, 0);
  await close();
});

test('an MKV with HEVC is converted on the server and plays', async () => {
  await open(/^video-hevc\.mkv/);
  const video = viewer().locator('video');
  // The conversion of a one-second clip is quick; its progress may flash by.
  await expect(video).toHaveAttribute('data-playback', 'converted', { timeout: 30_000 });
  await expect(video).toHaveAttribute('src', /\/video-preview\/file$/);
  const src = new URL((await video.getAttribute('src'))!, page.url()).href;
  const response = await page.request.get(src, { headers: { Range: 'bytes=0-3' } });
  expect(response.status()).toBe(206);
  expect(response.headers()['content-type']).toBe('video/webm');
  expect(await played(video)).toBeCloseTo(1, 0);
  await close();
  // Opened again, the cached preview plays at once.
  await open(/^video-hevc\.mkv/);
  await expect(viewer().locator('video')).toHaveAttribute('data-playback', 'converted');
  await close();
});

test('a broken video says why it cannot be played', async () => {
  await open(/^video-truncated\.mov/);
  await expect(viewer().getByRole('status')).toContainText('This file cannot be read as a video.');
  await expect(viewer().locator('video')).toHaveCount(0);
  await close();
});

const editor = () => page.getByRole('dialog', { name: /^Edit video-h264\.mov/ });

test('a video is trimmed, turned and muted as a saved edit with undo', async () => {
  await open(/^video-h264\.mov/);
  await viewer().getByRole('button', { name: 'Edit' }).click();
  await expect(editor()).toBeVisible();
  const video = editor().locator('video');
  await expect(video).toHaveAttribute('data-playback', 'original');
  await expect(editor()).toContainText('Clip 0:00.0 – 0:01.0 (0:01.0)');

  await editor().getByRole('slider', { name: /^Start/ }).fill('300');
  await expect(editor()).toContainText('Clip 0:00.3 – 0:01.0 (0:00.7)');
  await editor().getByRole('slider', { name: /^End/ }).fill('800');
  await expect(editor()).toContainText('Clip 0:00.3 – 0:00.8 (0:00.5)');
  await editor().getByRole('button', { name: 'Rotate right' }).click();
  await expect(video).toHaveAttribute('style', /rotate\(90deg\)/);
  await editor().getByRole('checkbox', { name: 'Remove the sound' }).check();
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.muted)).toBe(true);

  // Playing the clip starts at its start and stops at its end.
  await expect(video).toHaveAttribute('data-clip', '0.3-0.8');
  await editor().getByRole('button', { name: 'Play clip' }).click();
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => !v.paused || v.currentTime > 0.31)).toBe(true);
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused), { timeout: 5000 }).toBe(true);
  const stoppedAt = await video.evaluate((v: HTMLVideoElement) => v.currentTime);
  expect(stoppedAt).toBeGreaterThanOrEqual(0.75);
  expect(stoppedAt).toBeLessThan(0.95);

  // Undo takes back the sound, redo brings it again.
  await page.keyboard.press('Control+z');
  await expect(editor().getByRole('checkbox', { name: 'Remove the sound' })).not.toBeChecked();
  await page.keyboard.press('Control+Shift+z');
  await expect(editor().getByRole('checkbox', { name: 'Remove the sound' })).toBeChecked();
  await editor().getByRole('button', { name: 'Close editor' }).click();
  await expect(editor()).toBeHidden();
  await close();

  // The grid shows the turned poster; opened again, the edit is kept.
  const thumb = grid().getByRole('option', { name: /^video-h264\.mov/ }).locator('img');
  await expect(thumb).toHaveAttribute('src', /\?e=/);
  await expect.poll(() => thumb.evaluate((img: HTMLImageElement) => img.naturalHeight > img.naturalWidth)).toBe(true);
  await open(/^video-h264\.mov/);
  await expect(viewer().locator('video')).toHaveAttribute('data-edited', 'true');
  await expect(viewer().locator('video')).toHaveAttribute('style', /rotate\(90deg\)/);
  await close();
});

const exportDialog = () => page.getByRole('dialog', { name: /^Export \d+ videos?$/ });

/** Codec, width and height of each stream, and the duration in seconds. */
function probe(file: string): { streams: { codec_name: string; width?: number; height?: number }[]; duration: number } {
  const out = execFileSync('ffprobe', ['-v', 'error', '-show_entries', 'stream=codec_name,width,height:format=duration', '-of', 'json', file]);
  const info = JSON.parse(out.toString());
  return { streams: info.streams, duration: Number(info.format.duration) };
}

/** The one export folder created in `parent` since the last call. */
function newest(parent: string): string {
  const folders = readdirSync(parent).filter((n) => n.startsWith('imgstow-videos-')).sort();
  return join(parent, folders[folders.length - 1]!);
}

test('the editor exports the edited clip as a new file', async () => {
  await open(/^video-h264\.mov/);
  await viewer().getByRole('button', { name: 'Edit' }).click();
  await expect(editor()).toBeVisible();
  await editor().getByRole('button', { name: 'Export…' }).click();
  await expect(page.getByRole('dialog', { name: 'Export 1 video' })).toBeVisible();
  await exportDialog().getByLabel('Format').selectOption('webm_vp9');
  await expect(exportDialog()).toContainText('Free of licence fees');
  // A library folder is refused.
  await exportDialog().locator('#video-export-parent').fill(join(server.media, 'Clips'));
  await exportDialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(exportDialog().getByRole('alert')).toBeVisible();

  const parent = join(server.root, 'videos');
  mkdirSync(parent);
  await exportDialog().locator('#video-export-parent').fill(parent);
  await exportDialog().getByRole('button', { name: 'Export', exact: true }).click();
  await expect(exportDialog().getByRole('status')).toContainText('1 video exported', { timeout: 60_000 });

  const folder = newest(parent);
  expect(readdirSync(folder)).toEqual(['video-h264.webm']);
  // The clip 0.3–0.8 s, turned to portrait, without sound.
  const info = probe(join(folder, 'video-h264.webm'));
  expect(info.streams).toEqual([{ codec_name: 'vp9', width: 48, height: 64 }]);
  expect(info.duration).toBeGreaterThan(0.35);
  expect(info.duration).toBeLessThan(0.7);
  await page.keyboard.press('Escape');
  await expect(exportDialog()).toBeHidden();
  await editor().getByRole('button', { name: 'Close editor' }).click();
  await close();
});

test('the grid exports the selected videos and lists the ones it could not convert', async () => {
  await grid().getByRole('option').first().click();
  await page.keyboard.press('Control+a');
  await page.getByRole('button', { name: 'Export videos…' }).click();
  // Eleven media, four of them videos.
  await expect(page.getByRole('dialog', { name: 'Export 4 videos' })).toBeVisible();
  const formats = await exportDialog().getByLabel('Format').locator('option').evaluateAll((o) => o.map((e) => (e as HTMLOptionElement).value));
  expect(formats).toContain('webm_vp9');
  await exportDialog().getByLabel('Size').selectOption('480');
  await exportDialog().getByLabel('Quality').selectOption('small');
  await exportDialog().getByRole('button', { name: 'Export', exact: true }).click();
  const result = exportDialog().getByRole('status').filter({ hasText: 'exported' });
  await expect(result).toContainText('3 videos exported', { timeout: 90_000 });
  await expect(result).toContainText('1 medium not exported');

  const folder = newest(join(server.root, 'videos'));
  const files = readdirSync(folder).sort();
  expect(files.map((f) => f.replace(/\.[^.]+$/, ''))).toEqual(['video-h264', 'video-hevc', 'video-rot90']);
  // Never enlarged: the small fixtures keep their size.
  const hevc = probe(join(folder, files[1]!));
  expect(hevc.streams[0]).toMatchObject({ width: 64, height: 48 });
  // Only the failed video is tried again, with the same settings; it fails again.
  await exportDialog().getByRole('button', { name: 'Try again: 1 video' }).click();
  await expect(page.getByRole('dialog', { name: 'Export 1 video' })).toBeVisible();
  await expect(result).toContainText('0 videos exported', { timeout: 30_000 });
  await expect(result).toContainText('1 medium not exported');
  // The broken file is listed with its reason.
  await page.keyboard.press('Escape');
  await page.getByRole('contentinfo').getByRole('button', { name: /^Show problems/ }).click();
  await expect(page.getByRole('dialog').filter({ hasText: 'video-truncated.mov' })).toBeVisible();
  await page.keyboard.press('Escape');
});

test('originals are untouched', () => {
  expect(snapshot(server.media)).toEqual(before);
});
