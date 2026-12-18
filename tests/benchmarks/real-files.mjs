#!/usr/bin/env node
// Catalog benchmark with real files (PERF-01, PERF-02, PERF-03; M1 exit).
//
// Generates N small, valid and distinct JPEGs with EXIF in YYYY/MM folders, then
// drives a release `imgstow-server` over its HTTP API:
//
//   1. first scan of all files, second scan (nothing changed), peak memory
//   2. search and filter requests against the real catalog (p50 / p95)
//   3. warm start: restart with the same catalog until the first timeline page
//
//   cargo build --release -p imgstow-server
//   node tests/benchmarks/real-files.mjs --count 100000 --dir target/bench-media
//
// Options: --server <binary> (default target/release/imgstow-server),
// --tools (keep libvips/FFmpeg on PATH; by default the server runs without them,
// so background thumbnail rendering does not distort the scan times).
// Linux only for the memory figures (/proc).

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import {
  client, flag, generate, killAll, libraryWithFolder, option, p50p95, peakRss, repo, scan, startServer, stop,
} from './lib.mjs';

const count = Number(option('count', '100000'));
const dir = resolve(option('dir', join(repo, 'target/bench-media')));
const tools = flag('tools');

const media = generate(dir, count);
const data = mkdtempSync(join(tmpdir(), 'imgstow-bench-data-'));
try {
  let s = await startServer(data, dir, { tools });
  let api = client(s.url, s.key);
  await api.login();
  const { library, folder } = await libraryWithFolder(api, media);

  const first = await scan(api, folder.id);
  const rssScan = peakRss(s.child.pid);
  const second = await scan(api, folder.id);
  const j1 = first.job;
  const j2 = second.job;
  console.log(`\n${count} files, tools ${tools ? 'on' : 'off'}`);
  console.log(`first scan   ${first.seconds.toFixed(1)} s  (${Math.round(count / first.seconds)} files/s; added ${j1.added}, errors ${j1.error_count}, status ${j1.status})`);
  console.log(`second scan  ${second.seconds.toFixed(1)} s  (unchanged ${j2.unchanged}, added ${j2.added}, updated ${j2.updated}, missing ${j2.missing})`);
  console.log(`peak memory during scans ${rssScan.toFixed(0)} MiB (VmHWM)`);

  // Search and filters on the real catalog, warm, 20 runs each.
  const q = (params) => `/libraries/${library.id}/assets?limit=200&${params}`;
  const t = (params) => `/libraries/${library.id}/timeline?${params}`;
  const queries = [
    ['timeline summary', t('')],
    ['first page', q('')],
    ['search rare file name', q('q=IMG_04711')],
    ['search folder year', q('q=2019')],
    ['search all (camera make)', q('q=testmaker')],
    ['search + 3 stars filter', q('q=2019&min_rating=3')],
    ['search summary', t('q=2019')],
  ];
  console.log('\nrequest (HTTP, warm, ms p50 / p95)');
  for (const [name, path] of queries) {
    const samples = [];
    for (let i = 0; i < 22; i++) {
      const started = performance.now();
      await api.call('GET', path);
      if (i >= 2) samples.push(performance.now() - started);
    }
    console.log(`  ${name.padEnd(26)} ${p50p95(samples)}`);
  }
  await stop(s.child);

  // Warm start: same catalog, OS file cache warm.
  const starts = [];
  for (let i = 0; i < 5; i++) {
    s = await startServer(data, dir, { tools });
    api = client(s.url, s.key);
    await api.login();
    const [lib] = await api.call('GET', '/libraries');
    await api.call('GET', `/libraries/${lib.id}/folders`);
    await api.call('GET', `/libraries/${lib.id}/timeline`);
    await api.call('GET', `/libraries/${lib.id}/assets?limit=200`);
    starts.push({ listening: s.listening, usable: performance.now() - s.started });
    await stop(s.child);
  }
  console.log('\nwarm start (ms): listening / first timeline page');
  for (const x of starts) console.log(`  ${x.listening.toFixed(0)} / ${x.usable.toFixed(0)}`);
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  killAll();
  rmSync(data, { recursive: true, force: true });
}
