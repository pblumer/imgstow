#!/usr/bin/env node
// The extra Tauri configuration of a release build (ADR 0069, ADR 0070):
//   node packaging/tauri-release.mjs <out.json> [--msi] [--no-licence-agreement] [--tools <dir>]
// Puts LICENSE and the third-party notices (written by scripts/notices.mjs
// to target/notices) into the app's resources, sets the numeric MSI version
// and leaves the licence agreement out of the DMG. `--tools` puts the files of
// a folder (relative to the repository) into `tools` in the app's resources,
// which on Windows is the folder of the program.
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
const tools = flags.includes('--tools') ? flags[flags.indexOf('--tools') + 1] : undefined;
if (tools) {
  if (!['vipsthumbnail.exe', 'vipsthumbnail'].some((f) => existsSync(join(root, tools, f)))) throw new Error(`no media tools in ${tools}`);
  config.bundle.resources[`../../${tools}/`] = 'tools/';
}
if (flags.includes('--msi')) {
  const version = execFileSync('node', [join(root, 'scripts/version.mjs'), 'msi'], { encoding: 'utf8' }).trim();
  config.bundle.windows = { wix: { version } };
}
// The AGPL needs no consent to use the program; a click-through would only
// stand in the way of opening the image.
if (flags.includes('--no-licence-agreement')) config.bundle.licenseFile = null;
writeFileSync(out, JSON.stringify(config, null, 2) + '\n');
console.log(JSON.stringify(config));
