#!/usr/bin/env node
// The extra Tauri configuration of a release build (ADR 0069, ADR 0070):
//   node packaging/tauri-release.mjs <out.json> [--msi] [--no-licence-agreement]
// Puts LICENSE and the third-party notices (written by scripts/notices.mjs
// to target/notices) into the app's resources, sets the numeric MSI version
// and leaves the licence agreement out of the DMG.
import { execFileSync } from 'node:child_process';
import { existsSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const [out, ...flags] = process.argv.slice(2);
if (!out) throw new Error('usage: tauri-release.mjs <out.json> [--msi] [--no-licence-agreement]');
const notices = join(root, 'target/notices/THIRD-PARTY-NOTICES.txt');
if (!existsSync(notices)) throw new Error(`${notices} is missing: run scripts/notices.mjs first`);
// Paths relative to apps/desktop, where tauri.conf.json is.
const config = {
  bundle: {
    resources: {
      '../../LICENSE': 'LICENSE',
      '../../target/notices/THIRD-PARTY-NOTICES.txt': 'THIRD-PARTY-NOTICES.txt',
    },
  },
};
if (flags.includes('--msi')) {
  const version = execFileSync('node', [join(root, 'scripts/version.mjs'), 'msi'], { encoding: 'utf8' }).trim();
  config.bundle.windows = { wix: { version } };
}
// The AGPL needs no consent to use the program; a click-through would only
// stand in the way of opening the image.
if (flags.includes('--no-licence-agreement')) config.bundle.licenseFile = null;
writeFileSync(out, JSON.stringify(config, null, 2) + '\n');
console.log(JSON.stringify(config));
