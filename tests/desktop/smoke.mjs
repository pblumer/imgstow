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
  const run = async (script, args = []) => wd('POST', `${s}/execute/sync`, { script, args });
  // Everything runs as page script: WebKitWebDriver's element lookup and element
  // references need code that the app's frozen prototypes (Tauri
  // `freezePrototype`) do not allow, so no element handles are used.
  const textOf = (selector) => run('const e = document.querySelector(arguments[0]); return e && e.textContent.trim();', [selector]);
  const fill = (selector, value) =>
    run(
      `const e = document.querySelector(arguments[0]);
       if (!e) return false;
       e.focus();
       e.value = arguments[1];
       e.dispatchEvent(new Event('input', { bubbles: true }));
       return true;`,
      [selector, value],
    );
  const click = (selector) =>
    run('const e = document.querySelector(arguments[0]); if (!e || e.disabled) return false; e.click(); return true;', [selector]);

  // The window signs in by itself and shows the first start.
  assert.equal(await until('the first start', () => textOf('#onboarding-title')), 'Set up your library');
  const where = await run('return { host: location.hostname, hash: location.hash, tauri: "__TAURI_INTERNALS__" in window };');
  assert.equal(where.host, '127.0.0.1', 'the window shows the embedded API only');
  assert.ok(!where.hash.includes('key='), 'the access key is removed from the address');
  assert.ok(where.tauri, 'the native bridge is available');
  // The native folder dialog is offered (the select_folder command is granted).
  assert.ok(
    await run("return [...document.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Choose folder…');"),
    'the native folder dialog is offered',
  );

  // Onboarding with a typed path: the embedded server scans the folder.
  assert.ok(await fill('#library-name', 'Desktop'));
  assert.ok(await fill('#onboarding-folder', media));
  await until('the start button', () => click('button[type="submit"]'), 5_000);
  await until(`${photos.length} items`, async () => (await textOf('.header .count')) === `${photos.length} items`);
  // Thumbnails are served by the embedded API (or a placeholder without tools).
  await until('a tile', () => run('return document.querySelectorAll(\'[role="option"]\').length;'));

  // Servers (ADR 0059): the main window manages the list; a server is
  // checked before it is saved. The embedded API itself answers as a server.
  const ipc = (cmd, args = {}) =>
    run(
      `return window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(
         (value) => ({ ok: true, value }),
         (error) => ({ ok: false, error: String(error) }));`,
      [cmd, args],
    );
  assert.deepEqual((await ipc('list_servers')).value, []);
  const lan = await ipc('add_server', { name: 'LAN', address: 'http://192.168.1.5:8787' });
  assert.ok(!lan.ok && lan.error.includes('https://'), `plain http to another machine is refused: ${lan.error}`);
  const origin = await run('return location.origin;');
  const added = await ipc('add_server', { name: 'Here', address: origin });
  assert.ok(added.ok, `a compatible server is saved: ${added.error}`);
  assert.equal((await ipc('list_servers')).value.length, 1);
  assert.ok((await ipc('remove_server', { id: added.value.id })).ok);
  assert.deepEqual((await ipc('list_servers')).value, []);
  // The settings show the list in the main window.
  assert.ok(await click('button[aria-label="Settings"]'));
  await until('the servers section', () =>
    run("return [...document.querySelectorAll('summary')].some((s) => s.textContent.trim() === 'Servers');"),
  5_000);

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
