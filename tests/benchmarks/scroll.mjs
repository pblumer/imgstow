#!/usr/bin/env node
// Scrolling with real cached thumbnails (PERF-04; M1 exit).
//
// Generates (or reuses) N distinct JPEGs like real-files.mjs, scans them with the
// media tools on, renders the thumbnails of the first --warm media into the cache
// through the API, then opens the web UI in headless Chromium and scrolls the
// grid continuously while recording the time between animation frames.
//
//   cargo build --release -p imgstow-server   (web UI built into apps/web/dist)
//   (cd tests/e2e && npm ci && npx playwright install chromium)
//   node tests/benchmarks/scroll.mjs --count 100000 --dir target/bench-media
//
// Options: --warm <n> (default 3000), --server <binary>; IMGSTOW_E2E_CHROMIUM
// selects a system Chromium like in the E2E suite.

import { mkdtempSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { client, generate, killAll, libraryWithFolder, option, percentile, repo, scan, startServer } from './lib.mjs';

const require = createRequire(join(repo, 'tests/e2e/package.json'));
const { chromium } = require('@playwright/test');

const count = Number(option('count', '100000'));
const warm = Number(option('warm', '3000'));
const dir = resolve(option('dir', join(repo, 'target/bench-media')));

const media = generate(dir, count);
const data = mkdtempSync(join(tmpdir(), 'imgstow-bench-data-'));
let browser;
try {
  const s = await startServer(data, dir, { tools: true });
  const api = client(s.url, s.key);
  await api.login();
  const { library, folder } = await libraryWithFolder(api, media);
  const scanned = await scan(api, folder.id);
  console.log(`${count} files scanned with tools on in ${scanned.seconds.toFixed(1)} s (${scanned.job.status})`);

  // Thumbnails of the first `warm` media in timeline order (newest first).
  const ids = [];
  let cursor = null;
  while (ids.length < warm) {
    const page = await api.call('GET', `/libraries/${library.id}/assets?limit=200${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`);
    ids.push(...page.items.map((a) => a.id));
    if (!page.next_cursor) break;
    cursor = page.next_cursor;
  }
  ids.length = Math.min(ids.length, warm);
  const rendered = performance.now();
  let next = 0;
  await Promise.all(Array.from({ length: 8 }, async () => {
    while (next < ids.length) {
      const res = await api.raw('GET', `/assets/${ids[next++]}/thumbnail`);
      await res.arrayBuffer();
    }
  }));
  console.log(`${ids.length} thumbnails rendered into the cache in ${((performance.now() - rendered) / 1000).toFixed(1)} s`);

  browser = await chromium.launch({ executablePath: process.env.IMGSTOW_E2E_CHROMIUM || undefined });
  const page = await browser.newPage({ viewport: { width: 1400, height: 860 }, locale: 'en-US' });
  const opened = performance.now();
  await page.goto(s.loginUrl);
  await page.locator('.tile img').first().waitFor();
  console.log(`first thumbnail visible ${(performance.now() - opened).toFixed(0)} ms after navigation (incl. sign-in)`);
  await page.waitForTimeout(1000);

  console.log('\nscroll 3 s (headless Chromium 1400×860): frame ms p50 / p95 / max, frames > 25 ms, last tile, images loaded');
  for (const speed of [30, 100]) {
    await page.evaluate(() => (document.querySelector('.viewport').scrollTop = 0));
    await page.waitForTimeout(500);
    const r = await page.evaluate(async (px) => {
      const v = document.querySelector('.viewport');
      const deltas = [];
      let last = performance.now();
      const end = last + 3000;
      await new Promise((done) => {
        const step = (t) => {
          deltas.push(t - last);
          last = t;
          v.scrollTop += px;
          if (t < end) requestAnimationFrame(step);
          else done();
        };
        requestAnimationFrame(step);
      });
      // Let images in the final window finish decoding before counting.
      await new Promise((done) => setTimeout(done, 300));
      const tiles = [...v.querySelectorAll('.tile')];
      const images = [...v.querySelectorAll('.tile img')];
      return {
        deltas: deltas.slice(1),
        lastTile: Math.max(...tiles.map((t) => Number(t.dataset.index))),
        tiles: tiles.length,
        loaded: images.filter((i) => i.complete && i.naturalWidth > 0).length,
      };
    }, speed);
    const over = r.deltas.filter((d) => d > 25).length;
    console.log(
      `  ${String(speed).padStart(3)} px/frame: ${percentile(r.deltas, 0.5).toFixed(1)} / ${percentile(r.deltas, 0.95).toFixed(1)} / ${Math.max(...r.deltas).toFixed(1)}, ${over} of ${r.deltas.length}, tile ${r.lastTile}${r.lastTile >= ids.length ? ' (beyond the warmed thumbnails)' : ''}, ${r.loaded}/${r.tiles}`,
    );
  }
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  await browser?.close();
  killAll();
  rmSync(data, { recursive: true, force: true });
}
