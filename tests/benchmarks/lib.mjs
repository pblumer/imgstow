// Shared helpers for the benchmark scripts: start a release server, call its API,
// generate a folder of distinct JPEGs, simple percentiles.

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

export const repo = resolve(dirname(fileURLToPath(import.meta.url)), '../..');

/** Reads `--name value` from the command line. */
export function option(name, fallback) {
  const args = process.argv.slice(2);
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
}

export const flag = (name) => process.argv.slice(2).includes(`--${name}`);

/**
 * Generates `count` small, valid and distinct JPEGs with EXIF (a fixture with
 * eight unique bytes after its end marker) in `<dir>/media/YYYY/MM`. Kept between
 * runs; regenerated when the count changes.
 */
export function generate(dir, count) {
  const media = join(dir, 'media');
  const marker = join(dir, `.generated-${count}`);
  if (existsSync(marker)) return media;
  rmSync(dir, { recursive: true, force: true });
  const base = readFileSync(join(repo, 'tests/fixtures/media/exif-full-rot6.jpg'));
  const started = performance.now();
  for (let i = 0; i < count; i++) {
    const year = 2014 + (i % 12);
    const month = String(1 + ((i >> 4) % 12)).padStart(2, '0');
    const folder = join(media, String(year), month);
    if (i < 12 * 12 * 16) mkdirSync(folder, { recursive: true });
    const unique = Buffer.alloc(8);
    unique.writeBigUInt64BE(BigInt(i));
    const file = join(folder, `IMG_${String(i).padStart(6, '0')}.jpg`);
    writeFileSync(file, Buffer.concat([base, unique]));
    const t = new Date(Date.UTC(year, 0, 1) + i * 1000);
    utimesSync(file, t, t);
  }
  writeFileSync(marker, '');
  console.log(`generated ${count} files in ${((performance.now() - started) / 1000).toFixed(1)} s`);
  return media;
}

const running = new Set();
/** Kills every server this process started (also on errors and exit). */
export const killAll = () => running.forEach((c) => c.kill('SIGKILL'));
process.on('exit', killAll);

/**
 * Starts `target/release/imgstow-server` (or `--server`) on a random loopback
 * port. Without `tools` the media tools are hidden (PATH points nowhere), so
 * background thumbnail rendering does not distort scan times.
 */
export function startServer(data, mediaRoot, { tools = false } = {}) {
  const server = resolve(option('server', join(repo, 'target/release/imgstow-server')));
  const env = { ...process.env, RUST_LOG: process.env.IMGSTOW_BENCH_LOG ?? 'error' };
  delete env.IMGSTOW_ACCESS_KEY;
  if (!tools) env.PATH = '/nonexistent';
  const started = performance.now();
  const child = spawn(server, ['--data-dir', data, '--bind', '127.0.0.1:0', '--media-root', mediaRoot], {
    stdio: ['ignore', 'pipe', 'inherit'],
    env,
  });
  running.add(child);
  child.once('exit', () => running.delete(child));
  return new Promise((resolveStart, reject) => {
    child.once('exit', (code) => reject(new Error(`server exited with ${code}`)));
    createInterface({ input: child.stdout }).on('line', (line) => {
      const m = /^(http:\/\/127\.0\.0\.1:\d+)\/#key=(.+)$/.exec(line.trim());
      if (m) {
        resolveStart({ child, url: m[1], key: m[2], loginUrl: line.trim(), listening: performance.now() - started, started });
      }
    });
  });
}

export async function stop(child) {
  const exited = new Promise((r) => child.once('exit', r));
  child.kill('SIGTERM');
  await exited;
}

/** A minimal API client with the session cookie and the CSRF headers. */
export function client(url, key) {
  let cookie = '';
  const raw = async (method, path, body) => {
    const res = await fetch(`${url}/api/v1${path}`, {
      method,
      headers: {
        ...(body ? { 'content-type': 'application/json' } : {}),
        ...(method !== 'GET' ? { origin: url, 'x-imgstow-request': '1' } : {}),
        ...(cookie ? { cookie } : {}),
      },
      body: body ? JSON.stringify(body) : undefined,
    });
    const set = res.headers.get('set-cookie');
    if (set) cookie = set.split(';')[0];
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${await res.text()}`);
    return res;
  };
  const call = async (method, path, body) => {
    const res = await raw(method, path, body);
    return res.status === 204 ? null : res.json();
  };
  return { raw, call, login: () => call('POST', '/session', { access_key: key }) };
}

export async function waitJob(api, id) {
  for (;;) {
    const job = await api.call('GET', `/jobs/${id}`);
    if (!['queued', 'running'].includes(job.status)) return job;
    await new Promise((r) => setTimeout(r, 100));
  }
}

/** Creates a library with one referenced folder and scans it once. */
export async function libraryWithFolder(api, path) {
  const library = await api.call('POST', '/libraries', { name: 'Bench' });
  const folder = await api.call('POST', `/libraries/${library.id}/folders`, { path });
  return { library, folder };
}

export async function scan(api, folderId) {
  const started = performance.now();
  const job = await waitJob(api, (await api.call('POST', `/folders/${folderId}/scans`)).id);
  return { seconds: (performance.now() - started) / 1000, job };
}

export function percentile(samples, p) {
  const s = [...samples].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor(p * s.length))];
}

export const p50p95 = (samples) => `${percentile(samples, 0.5).toFixed(1)} / ${percentile(samples, 0.95).toFixed(1)}`;

/** Peak resident memory of a process in MiB (Linux). */
export function peakRss(pid) {
  const status = readFileSync(`/proc/${pid}/status`, 'utf8');
  return Number(/VmHWM:\s+(\d+)/.exec(status)[1]) / 1024;
}
