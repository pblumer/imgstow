// Desktop smoke test (QA-04): starts the Tauri app through tauri-driver and
// drives its real window over the W3C WebDriver protocol. No dependencies:
// Node's fetch speaks to the driver. Linux only (WebKitWebDriver).
//
//   IMGSTOW_DESKTOP_BIN=target/debug/imgstow-desktop xvfb-run -a node tests/desktop/smoke.mjs
//
// The app gets a fresh data folder (XDG_DATA_HOME) and a copy of the test media.
import { spawn } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, '../..');
const app = resolve(process.env.IMGSTOW_DESKTOP_BIN ?? join(repo, 'target/debug/imgstow-desktop'));
const driverBin = process.env.TAURI_DRIVER ?? 'tauri-driver';
const port = Number(process.env.TAURI_DRIVER_PORT ?? 4444);
const base = `http://127.0.0.1:${port}`;

const root = mkdtempSync(join(tmpdir(), 'imgstow-desktop-'));
const media = join(root, 'media');
mkdirSync(media);
const fixtures = join(repo, 'tests/fixtures/media');
const photos = ['exif-full-rot6.jpg', 'exif-south-west.jpg', 'no-exif.png'];
for (const name of photos) copyFileSync(join(fixtures, name), join(media, name));

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function wd(method, path, body) {
  const response = await fetch(base + path, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const payload = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(`${method} ${path}: ${response.status} ${JSON.stringify(payload)}`);
  return payload.value;
}

/** Waits until `probe` returns a truthy value (errors count as "not yet"). */
async function until(what, probe, timeout = 30_000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try {
      const value = await probe();
      if (value) return value;
    } catch (err) {
      last = err;
    }
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${what}${last ? `: ${last.message}` : ''}`);
}

const ELEMENT = 'element-6066-11e4-a52f-4f735466cecc';

const driver = spawn(driverBin, ['--port', String(port)], {
  stdio: ['ignore', 'inherit', 'inherit'],
  env: { ...process.env, XDG_DATA_HOME: join(root, 'data'), XDG_CONFIG_HOME: join(root, 'config') },
});
let session;
let failed = false;
try {
  await until('tauri-driver', async () => (await fetch(`${base}/status`)).ok, 20_000);
  session = (
    await wd('POST', '/session', {
      capabilities: { alwaysMatch: { browserName: 'wry', 'tauri:options': { application: app } } },
    })
  ).sessionId;
  const s = `/session/${session}`;
  const find = async (using, value) => (await wd('POST', `${s}/element`, { using, value }))[ELEMENT];
  const text = async (el) => wd('GET', `${s}/element/${el}/text`);
  const run = async (script, args = []) => wd('POST', `${s}/execute/sync`, { script, args });

  // Diagnostics: what the driver sees (the window navigates right after start).
  const seen = async () => ({
    handles: await wd('GET', `${s}/window/handles`).catch((e) => e.message),
    url: await wd('GET', `${s}/url`).catch((e) => e.message),
    probe: await run(
      'return { href: location.href, ready: document.readyState, title: !!document.querySelector("#onboarding-title") };',
    ).catch((e) => e.message),
  });
  // The window signs in by itself and shows the first start.
  const heading = await until('the first start', async () => {
    try {
      return await find('css selector', '#onboarding-title');
    } catch (err) {
      console.error(JSON.stringify(await seen()));
      throw err;
    }
  });
  assert.equal(await text(heading), 'Set up your library');
  const where = await run('return { host: location.hostname, hash: location.hash, tauri: "__TAURI_INTERNALS__" in window };');
  assert.equal(where.host, '127.0.0.1', 'the window shows the embedded API only');
  assert.ok(!where.hash.includes('key='), 'the access key is removed from the address');
  assert.ok(where.tauri, 'the native bridge is available');
  // The native folder dialog is offered (the select_folder command is granted).
  await find('xpath', "//button[normalize-space()='Choose folder…']");

  // Onboarding with a typed path: the embedded server scans the folder.
  const name = await find('css selector', '#library-name');
  await wd('POST', `${s}/element/${name}/clear`, {});
  await wd('POST', `${s}/element/${name}/value`, { text: 'Desktop' });
  const folder = await find('css selector', '#onboarding-folder');
  await wd('POST', `${s}/element/${folder}/value`, { text: media });
  await wd('POST', `${s}/element/${await find('css selector', 'button[type="submit"]')}/click`, {});
  await until(`${photos.length} items`, async () => {
    const count = await find('css selector', '.header .count');
    return (await text(count)) === `${photos.length} items`;
  });
  // Thumbnails are served by the embedded API (or a placeholder without tools).
  await until('a tile', () => find('css selector', '[role="option"]'));

  // The originals were only read.
  for (const file of readdirSync(media)) {
    assert.equal(statSync(join(media, file)).size, statSync(join(fixtures, file)).size);
  }
  console.log('desktop smoke test passed');
} catch (err) {
  failed = true;
  console.error(err);
  if (session) {
    try {
      const shot = await wd('GET', `/session/${session}/screenshot`);
      const file = join(process.env.IMGSTOW_DESKTOP_ARTIFACTS ?? root, 'failure.png');
      (await import('node:fs')).writeFileSync(file, Buffer.from(shot, 'base64'));
      console.error(`screenshot: ${file}`);
    } catch {
      // No screenshot; the error above is what counts.
    }
  }
} finally {
  if (session) await wd('DELETE', `/session/${session}`).catch(() => {});
  driver.kill();
  if (!failed) rmSync(root, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
