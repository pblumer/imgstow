#!/usr/bin/env node
// The one version of imgstow (ADR 0068), kept equal in every file that
// names it.
//   node scripts/version.mjs check            all files name the same version
//   node scripts/version.mjs check v0.1.0-beta.1   ... and it is this tag's
//   node scripts/version.mjs set 0.1.0-beta.1      writes it everywhere
// After `set`, regenerate the API document and its types:
//   IMGSTOW_UPDATE_OPENAPI=1 cargo test -p imgstow-api --test openapi
//   (cd apps/web && npm run gen:api)
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
// SemVer with an optional pre-release such as `beta.1` (no build metadata).
const VERSION = /^\d+\.\d+\.\d+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$/;

// `times`: how many `"version": "…"` fields to rewrite (a lock file names the
// package twice); 0 for generated files, which are only checked.
const json = (file, get, times) => ({ file, kind: 'json', get, times });
const FILES = [
  {
    file: 'Cargo.toml',
    kind: 'text',
    // The workspace's own version, in [workspace.package].
    pattern: /(\[workspace\.package\][^[]*?\nversion = ")([^"]+)(")/,
  },
  json('apps/web/package.json', (j) => j.version, 1),
  json('apps/web/package-lock.json', (j) => [j.version, j.packages[''].version], 2),
  json('tests/e2e/package.json', (j) => j.version, 1),
  json('tests/e2e/package-lock.json', (j) => [j.version, j.packages[''].version], 2),
  json('apps/desktop/tauri.conf.json', (j) => j.version, 1),
  // Generated from the server's version; checked, rewritten by its generator.
  json('docs/api/openapi.json', (j) => j.info.version, 0),
];

function read(entry) {
  const text = readFileSync(join(root, entry.file), 'utf8');
  if (entry.kind === 'text') {
    const found = text.match(entry.pattern);
    if (!found) throw new Error(`${entry.file}: no version found`);
    return { text, version: found[2] };
  }
  const found = entry.get(JSON.parse(text));
  const all = Array.isArray(found) ? found : [found];
  if (all.some((v) => v !== all[0])) throw new Error(`${entry.file} names different versions: ${all.join(', ')}`);
  return { text, version: all[0] };
}

function check(tag) {
  const versions = FILES.map((entry) => ({ file: entry.file, version: read(entry).version }));
  const wanted = versions[0].version;
  const wrong = versions.filter((v) => v.version !== wanted);
  for (const v of versions) console.log(`${v.version}\t${v.file}`);
  if (!VERSION.test(wanted)) throw new Error(`${wanted} is not a version like 0.1.0 or 0.1.0-beta.1`);
  if (wrong.length > 0) throw new Error(`these files name another version than ${wanted}: ${wrong.map((w) => w.file).join(', ')}`);
  if (tag !== undefined && tag !== `v${wanted}`) throw new Error(`the tag ${tag} does not match the version ${wanted} (expected v${wanted})`);
  console.log(`version ${wanted} everywhere${tag ? `, matching ${tag}` : ''}`);
}

function set(version) {
  if (!VERSION.test(version)) throw new Error(`${version} is not a version like 0.1.0 or 0.1.0-beta.1`);
  for (const entry of FILES) {
    if (entry.kind === 'json' && entry.times === 0) continue;
    const current = read(entry);
    let text;
    if (entry.kind === 'text') {
      text = current.text.replace(entry.pattern, `$1${version}$3`);
    } else {
      // Only the fields themselves change: the file keeps its layout.
      const field = `"version": ${JSON.stringify(current.version)}`;
      text = current.text;
      for (let i = 0; i < entry.times; i++) {
        if (!text.includes(field)) throw new Error(`${entry.file}: ${field} not found`);
        text = text.replace(field, `"version": ${JSON.stringify(version)}`);
      }
    }
    writeFileSync(join(root, entry.file), text);
    console.log(`${version}\t${entry.file}`);
  }
  console.log('Now regenerate docs/api/openapi.json and apps/web/src/lib/api-types.ts (see the top of this script).');
}

const [command, argument] = process.argv.slice(2);
try {
  if (command === 'check') check(argument);
  else if (command === 'set' && argument) set(argument);
  else throw new Error('usage: version.mjs check [vTAG] | set <version>');
} catch (err) {
  console.error(`version: ${err.message}`);
  process.exit(1);
}
