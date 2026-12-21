// Starts an imgstow server for one spec file: a temporary folder with the
// reproducible media, a fresh data folder, a random loopback port and the
// one-time setup link the new server prints (ADR 0054).
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline';
import { expect, type Page } from '@playwright/test';

const here = dirname(fileURLToPath(import.meta.url));
export const repo = resolve(here, '../../..');
const fixtures = join(repo, 'tests/fixtures/media');

export interface Server {
  /** Base URL, e.g. http://127.0.0.1:41234 */
  url: string;
  /** Setup link of the new server, with the one-time setup token in the fragment. */
  setupUrl: string;
  /** Allowed media root of the server; everything below lives in it. */
  root: string;
  /** Referenced folder with photos and videos. */
  media: string;
  /** A "memory card" to import from. */
  card: string;
  stop(): Promise<void>;
}

/** Copies a fixture to `dest`, creating folders. */
function put(name: string, dest: string): void {
  mkdirSync(dirname(dest), { recursive: true });
  cpSync(join(fixtures, name), dest);
}

/** The media layout every spec starts with. */
function layout(media: string, card: string): void {
  put('exif-full-rot6.jpg', join(media, '2024/Rome/exif-full-rot6.jpg'));
  put('exif-south-west.jpg', join(media, '2024/Rome/exif-south-west.jpg'));
  put('exif-digitized-only.jpg', join(media, '2024/exif-digitized-only.jpg'));
  put('no-exif.png', join(media, 'Scans/no-exif.png'));
  put('photo.avif', join(media, 'Scans/photo.avif'));
  put('video-rot90.mp4', join(media, 'Videos/video-rot90.mp4'));
  put('not-an-image.jpg', join(media, 'Broken/not-an-image.jpg'));
  // An identical copy in another folder (duplicates).
  put('exif-south-west.jpg', join(media, 'Copies/exif-south-west.jpg'));
  put('exif-placeholder-date.jpg', join(card, 'DCIM/100CANON/IMG_0001.jpg'));
  put('exif-full-rot6.jpg', join(card, 'DCIM/100CANON/IMG_0002.jpg'));
  put('no-exif.png', join(card, 'DCIM/101CANON/IMG_0003.png'));
}

/**
 * With IMGSTOW_E2E_POSTGRES (the address of a role that may create databases,
 * e.g. from scripts/with-postgres.sh) every server gets its catalog in a new
 * PostgreSQL database (ADR 0063), created with `imgstow-server create-database`.
 */
function newDatabase(bin: string, env: NodeJS.ProcessEnv): string | undefined {
  const admin = process.env.IMGSTOW_E2E_POSTGRES;
  if (!admin) return undefined;
  const url = new URL(admin);
  url.pathname = `/imgstow_e2e_${process.pid}_${Date.now()}_${Math.floor(Math.random() * 1e6)}`;
  const created = spawnSync(bin, ['create-database'], {
    env: { ...env, IMGSTOW_DATABASE_URL: url.toString() },
    encoding: 'utf8',
  });
  if (created.status !== 0) throw new Error(`cannot create the test database: ${created.stderr}`);
  return url.toString();
}

export async function startServer(): Promise<Server> {
  const root = mkdtempSync(join(tmpdir(), 'imgstow-e2e-'));
  const media = join(root, 'media');
  const card = join(root, 'card');
  const data = join(root, 'data');
  layout(media, card);
  const bin = process.env.IMGSTOW_SERVER_BIN ?? join(repo, 'target/debug/imgstow-server');
  // Without IMGSTOW_SETUP_TOKEN the server makes a new token and prints the link.
  const env = { ...process.env, RUST_LOG: 'warn' };
  delete env.IMGSTOW_ACCESS_KEY;
  delete env.IMGSTOW_SETUP_TOKEN;
  delete env.IMGSTOW_DATABASE_URL;
  const database = newDatabase(bin, env);
  if (database) env.IMGSTOW_DATABASE_URL = database;
  const child: ChildProcess = spawn(
    bin,
    ['--data-dir', data, '--bind', '127.0.0.1:0', '--media-root', root],
    { stdio: ['ignore', 'pipe', 'pipe'], env },
  );
  let stderr = '';
  child.stderr!.on('data', (chunk) => (stderr += chunk));
  const setupUrl = await new Promise<string>((resolveUrl, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start: ${stderr}`)), 20_000);
    child.once('exit', (code) => reject(new Error(`server exited with ${code}: ${stderr}`)));
    createInterface({ input: child.stdout! }).on('line', (line) => {
      if (/^http:\/\/127\.0\.0\.1:\d+\/#setup=/.test(line.trim())) {
        clearTimeout(timer);
        resolveUrl(line.trim());
      }
    });
  });
  const url = setupUrl.slice(0, setupUrl.indexOf('/#'));
  return {
    url,
    setupUrl,
    root,
    media,
    card,
    async stop() {
      if (child.exitCode === null) {
        const exited = new Promise((r) => child.once('exit', r));
        child.kill('SIGTERM');
        await exited;
      }
      rmSync(root, { recursive: true, force: true });
    },
  };
}

/** Path -> SHA-256 and modification time of every file below `dir`. */
export function snapshot(dir: string): Record<string, string> {
  const out: Record<string, string> = {};
  const walk = (d: string) => {
    for (const name of readdirSync(d)) {
      const path = join(d, name);
      const stat = statSync(path);
      if (stat.isDirectory()) walk(path);
      else out[relative(dir, path)] = `${createHash('sha256').update(readFileSync(path)).digest('hex')} ${stat.mtimeMs}`;
    }
  };
  walk(dir);
  return out;
}

/** The first administrator every spec creates. */
export const ADMIN = { name: 'Anna', username: 'anna', password: 'anna e2e password' };

/** Opens the setup link and creates the first administrator. */
export async function setUpAdmin(page: Page, server: Server): Promise<void> {
  // A fresh load: a change of the #fragment alone would not reload the app.
  await page.goto('about:blank');
  await page.goto(server.setupUrl);
  await expect(page.getByRole('heading', { name: 'Set up imgstow' })).toBeVisible();
  await page.getByLabel('Your name').fill(ADMIN.name);
  await page.getByLabel('User name').fill(ADMIN.username);
  await page.getByLabel('Password', { exact: true }).fill(ADMIN.password);
  await page.getByLabel('Repeat the password').fill(ADMIN.password);
  await page.getByRole('button', { name: 'Create administrator' }).click();
}

/** Signs in with an account on the sign-in page. */
export async function signIn(page: Page, username: string, password: string): Promise<void> {
  await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible();
  await page.getByLabel('User name').fill(username);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Sign in' }).click();
}

/** Creates the administrator and sets up the library with the media folder. */
export async function setUpLibrary(page: Page, server: Server): Promise<void> {
  await setUpAdmin(page, server);
  await page.getByLabel('Library name').fill('Family');
  await page.locator('#onboarding-folder').fill(server.media);
  await page.getByRole('button', { name: 'Add folder and start scanning' }).click();
  await expect(count(page)).toHaveText('8 items', { timeout: 30_000 });
}

/** Item count of the current view, e.g. "8 items". */
export function count(page: Page) {
  return page.locator('.header .count');
}
