#!/usr/bin/env node
// Third-party notices and a software bill of materials for one artefact
// (ADR 0070). No dependencies: it reads `cargo tree`, the crates' own
// licence files in Cargo's registry and the web app's lock file.
//
//   node scripts/notices.mjs <imgstow-server|imgstow-desktop> <out-dir>
//        [--target <rust target triple>] [--name <artefact name>]
//        [--media-tools <folder>[,<folder>]]  (packages of packaging/windows or packaging/macos)
//        [--debian-packages <file of `dpkg-query -W -f '${Package}\t${Version}\t${source:Package}\n'`>]
//
// Writes <out-dir>/THIRD-PARTY-NOTICES.txt (every licence text, identical
// texts once) and <out-dir>/<name>.cdx.json (CycloneDX 1.6). Run
// `cargo fetch --locked` first so that every crate's source is there.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

// Web packages whose code is in the built web app: the runtime dependencies
// of apps/web and the parts of Svelte that the compiled components import.
// Everything else in the lock file is build tooling and is not shipped.
const BUNDLED_WEB = ['@tauri-apps/api', 'svelte', 'clsx', 'esm-env'];

function usage(message) {
  console.error(`notices: ${message}`);
  console.error('usage: notices.mjs <imgstow-server|imgstow-desktop> <out-dir> [--target T] [--name N] [--debian-packages F]');
  process.exit(2);
}

const args = process.argv.slice(2);
const [pkg, out] = args;
if (!pkg || !out || pkg.startsWith('--') || out.startsWith('--')) usage('package and output folder are required');
if (!['imgstow-server', 'imgstow-desktop'].includes(pkg)) usage(`unknown package ${pkg}`);
const option = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
};
const target = option('--target');
const debianFile = option('--debian-packages');
const toolFolders = option('--media-tools')?.split(',') ?? [];

const workspace = readFileSync(join(root, 'Cargo.toml'), 'utf8');
const version = workspace.match(/\[workspace\.package\][^[]*?\nversion = "([^"]+)"/)[1];
const name = option('--name') ?? `${pkg}-${version}`;

// ----- Rust crates -------------------------------------------------------------

const treeArgs = ['tree', '--locked', '-p', pkg, '-e', 'normal', '--prefix', 'none', '-f', '{p}\t{l}\t{r}'];
if (target) treeArgs.push('--target', target);
const tree = execFileSync('cargo', treeArgs, { cwd: root, encoding: 'utf8', maxBuffer: 64 << 20 });
const crates = new Map();
for (const line of tree.split('\n')) {
  const [package_, license, repository] = line.split('\t');
  if (!package_) continue;
  // Path dependencies are imgstow's own crates: "name v1.0.0 (/path)".
  if (/\(\/|\([A-Za-z]:\\/.test(package_)) continue;
  const found = package_.replace(/ \((\*|proc-macro)\)/g, '').match(/^(\S+) v(\S+)$/);
  if (!found) continue;
  const [, crate, crateVersion] = found;
  crates.set(`${crate}@${crateVersion}`, { crate, version: crateVersion, license, repository });
}

// Checksums of the crate archives, from Cargo.lock.
const checksums = new Map();
for (const block of readFileSync(join(root, 'Cargo.lock'), 'utf8').split('[[package]]')) {
  const n = block.match(/\nname = "([^"]+)"/);
  const v = block.match(/\nversion = "([^"]+)"/);
  const c = block.match(/\nchecksum = "([^"]+)"/);
  if (n && v && c) checksums.set(`${n[1]}@${v[1]}`, c[1]);
}

const registry = join(process.env.CARGO_HOME ?? join(homedir(), '.cargo'), 'registry', 'src');
const registries = existsSync(registry) ? readdirSync(registry).map((d) => join(registry, d)) : [];
const LICENCE_FILE = /^(licen[cs]e|copying|notice|copyright|authors)([-._].*)?$/i;

function licenceFiles(crate, crateVersion) {
  for (const dir of registries) {
    const source = join(dir, `${crate}-${crateVersion}`);
    if (!existsSync(source)) continue;
    return readdirSync(source)
      .filter((f) => LICENCE_FILE.test(f) && statSync(join(source, f)).isFile())
      .sort()
      .map((f) => ({ file: f, text: readFileSync(join(source, f), 'utf8') }));
  }
  throw new Error(`the source of ${crate} ${crateVersion} is not in ${registry}; run cargo fetch --locked`);
}

// A crate without a licence file: the standard text of a licence it may be
// used under, with the authors from its Cargo.toml as copyright holders.
// MPL-2.0 needs no text in the program, only where its source is (§3.2).
const MIT = (holders) => `Copyright (c) ${holders}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;
const BSD3 = (holders) => `Copyright (c) ${holders}

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors
   may be used to endorse or promote products derived from this software
   without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

function standardText(crate, crateVersion, license) {
  const source = registries.map((d) => join(d, `${crate}-${crateVersion}`)).find((d) => existsSync(d));
  const manifest = source ? readFileSync(join(source, 'Cargo.toml'), 'utf8') : '';
  const authors = manifest.match(/\nauthors = \[([^\]]*)\]/);
  const holders = authors
    ? [...authors[1].matchAll(/"([^"]+)"/g)].map((a) => a[1].replace(/\s*<[^>]*>/, '')).join(', ')
    : `the ${crate} authors`;
  const options = spdx(license).split(/\s+OR\s+/).map((o) => o.replace(/[()]/g, '').trim());
  if (options.includes('MIT')) return { file: 'MIT (standard text)', text: MIT(holders) };
  if (options.includes('BSD-3-Clause')) return { file: 'BSD-3-Clause (standard text)', text: BSD3(holders) };
  if (options.includes('MPL-2.0')) {
    return {
      file: 'MPL-2.0 notice',
      text: `${crate} ${crateVersion} is subject to the Mozilla Public License, v. 2.0, which
is at https://mozilla.org/MPL/2.0/. Its source code is available unchanged at
https://crates.io/crates/${crate}/${crateVersion}.`,
    };
  }
  throw new Error(`${crate} ${crateVersion} ships no licence file and is under ${license}: add its text to scripts/notices.mjs`);
}

// Old crates write "MIT/Apache-2.0": as an SPDX expression that is an OR.
const spdx = (license) => (license ? license.replace(/\s*\/\s*/g, ' OR ') : '');

// ----- Web packages --------------------------------------------------------------

const lock = JSON.parse(readFileSync(join(root, 'apps/web/package-lock.json'), 'utf8'));
const runtime = Object.keys(JSON.parse(readFileSync(join(root, 'apps/web/package.json'), 'utf8')).dependencies ?? {});
const unlisted = runtime.filter((d) => !BUNDLED_WEB.includes(d));
if (unlisted.length > 0) {
  throw new Error(`apps/web depends on ${unlisted.join(', ')}: add them to BUNDLED_WEB in scripts/notices.mjs`);
}
const web = BUNDLED_WEB.map((p) => {
  const entry = lock.packages[`node_modules/${p}`];
  if (!entry) throw new Error(`${p} is not in apps/web/package-lock.json`);
  const dir = join(root, 'apps/web/node_modules', p);
  const files = existsSync(dir)
    ? readdirSync(dir)
        .filter((f) => LICENCE_FILE.test(f))
        .sort()
        .map((f) => ({ file: f, text: readFileSync(join(dir, f), 'utf8') }))
    : [];
  if (files.length === 0) throw new Error(`no licence file of ${p} in apps/web/node_modules; run npm ci there`);
  return { name: p, version: entry.version, license: entry.license, integrity: entry.integrity, files };
});

// ----- Debian packages (the server image) ----------------------------------------

const debian = debianFile
  ? readFileSync(debianFile, 'utf8')
      .split('\n')
      .filter(Boolean)
      .map((l) => {
        const [p, v, source] = l.split('\t');
        return { name: p, version: v, source: source || p };
      })
  : [];

// ----- Bundled media tools (Windows, macOS) --------------------------------------

// packaging/collect.py wrote what is in them and their licences.
const tools = toolFolders.flatMap((folder) =>
  JSON.parse(readFileSync(join(root, folder, 'components.json'), 'utf8')).map((c) => {
    const dir = join(root, folder, 'licences', c.name.replaceAll(' ', '-'));
    const files = readdirSync(dir)
      .sort()
      .map((f) => ({ file: f, text: readFileSync(join(dir, f), 'utf8') }));
    if (files.length === 0) throw new Error(`no licence file of ${c.name} in ${dir}`);
    return { ...c, files };
  }),
);

// ----- Notices ----------------------------------------------------------------------

const groups = new Map(); // text hash -> { text, owners: [] }
const without = [];
const add = (owner, files) => {
  for (const { file, text } of files) {
    const key = createHash('sha256').update(text.replace(/\s+/g, ' ').trim()).digest('hex');
    if (!groups.has(key)) groups.set(key, { text, owners: [] });
    groups.get(key).owners.push(`${owner} (${file})`);
  }
};
const rust = [...crates.values()].sort((a, b) => a.crate.localeCompare(b.crate) || a.version.localeCompare(b.version));
for (const c of rust) {
  const files = licenceFiles(c.crate, c.version);
  if (files.length === 0) {
    without.push(`${c.crate} ${c.version}`);
    add(`${c.crate} ${c.version}`, [standardText(c.crate, c.version, c.license)]);
  } else {
    add(`${c.crate} ${c.version}`, files);
  }
}
for (const w of web) add(`${w.name} ${w.version} (npm)`, w.files);
for (const t of tools) add(`${t.name} ${t.version}`.trim(), t.files);

const rule = '='.repeat(78);
let notices = `Third-party software in ${name}
${rule}

imgstow is licensed under the GNU Affero General Public License, version 3
only (AGPL-3.0-only); see LICENSE. Its source code:
https://github.com/pblumer/imgstow

This file lists the third-party components built into ${pkg}${target ? ` for ${target}` : ''}
and the licence texts they ship. Identical texts are given once, with every
component that ships them.${
  tools.length > 0
    ? `\n\nThe media tools libvips and FFmpeg in the folder "tools" are separate programs\nunder the GNU Lesser General Public License; FFmpeg is LGPL 2.1 or later, built\nwithout its GPL parts. Their libraries are separate files (DLLs, dylibs)\nand may be replaced.\nThe sources they were built from are attached to the same release:\nhttps://github.com/pblumer/imgstow/releases/tag/v${version}`
    : pkg === 'imgstow-desktop' || debian.length === 0
    ? '\n\nThe media tools libvips and FFmpeg are not part of this program: they are\ninstalled separately and keep their own licences.'
    : ''
}

Components (${rust.length} Rust crates, ${web.length} web packages${debian.length ? `, ${debian.length} Debian packages` : ''}):

`;
for (const c of rust) notices += `  ${c.crate} ${c.version}  ${spdx(c.license) || '(see licence text)'}\n`;
for (const w of web) notices += `  ${w.name} ${w.version} (npm)  ${w.license}\n`;
if (tools.length > 0) {
  notices += '\nMedia tools and their libraries:\n\n';
  for (const t of tools) notices += `  ${`${t.name} ${t.version}`.trim()}  ${t.license}\n`;
}
if (debian.length > 0) {
  notices += `\nDebian packages of the image; their licences and copyrights are in\n/usr/share/doc/<package>/copyright inside the image, their sources at\nhttps://sources.debian.org:\n\n`;
  for (const d of debian) notices += `  ${d.name} ${d.version}\n`;
}
if (without.length > 0) {
  notices += `\nThese crates ship no licence file; below is the standard text of their licence\nwith the authors they name:\n\n`;
  for (const o of without) notices += `  ${o}\n`;
}
for (const { text, owners } of [...groups.values()].sort((a, b) => a.owners[0].localeCompare(b.owners[0]))) {
  notices += `\n${rule}\n${owners.join('\n')}\n${rule}\n\n${text.trimEnd()}\n`;
}

// ----- CycloneDX ------------------------------------------------------------------------

// Reproducible: the time of the commit, a serial number from the content.
const epoch = process.env.SOURCE_DATE_EPOCH
  ?? execFileSync('git', ['log', '-1', '--format=%ct'], { cwd: root, encoding: 'utf8' }).trim();
const timestamp = new Date(Number(epoch) * 1000).toISOString().replace(/\.000Z$/, 'Z');
const purl = (type, n, v) => `pkg:${type}/${n.startsWith('@') ? `%40${n.slice(1)}` : n}@${encodeURIComponent(v)}`;
const licenses = (expression) => (expression ? [{ expression }] : []);
const components = [
  ...rust.map((c) => ({
    type: 'library',
    'bom-ref': purl('cargo', c.crate, c.version),
    name: c.crate,
    version: c.version,
    purl: purl('cargo', c.crate, c.version),
    licenses: licenses(spdx(c.license)),
    ...(checksums.has(`${c.crate}@${c.version}`)
      ? { hashes: [{ alg: 'SHA-256', content: checksums.get(`${c.crate}@${c.version}`) }] }
      : {}),
    ...(c.repository ? { externalReferences: [{ type: 'vcs', url: c.repository }] } : {}),
  })),
  ...web.map((w) => ({
    type: 'library',
    'bom-ref': purl('npm', w.name, w.version),
    name: w.name,
    version: w.version,
    purl: purl('npm', w.name, w.version),
    licenses: licenses(w.license),
    ...(w.integrity?.startsWith('sha512-')
      ? { hashes: [{ alg: 'SHA-512', content: Buffer.from(w.integrity.slice(7), 'base64').toString('hex') }] }
      : {}),
  })),
  ...tools.map((t) => {
    const id = t.name.toLowerCase().replaceAll(' ', '-');
    const ref = t.version ? purl('generic', id, t.version) : `pkg:generic/${id}`;
    return {
      type: 'library',
      'bom-ref': ref,
      name: t.name,
      ...(t.version ? { version: t.version } : {}),
      purl: ref,
      // Names such as "libtiff" and "IJG" are SPDX identifiers too.
      licenses: licenses(t.license),
      ...(t.sha256 ? { hashes: [{ alg: 'SHA-256', content: t.sha256 }] } : {}),
    };
  }),
  ...debian.map((d) => ({
    type: 'library',
    'bom-ref': purl('deb', `debian/${d.name}`, d.version),
    name: d.name,
    version: d.version,
    purl: `${purl('deb', `debian/${d.name}`, d.version)}?distro=debian-13`,
  })),
];
const body = {
  bomFormat: 'CycloneDX',
  specVersion: '1.6',
  version: 1,
  metadata: {
    timestamp,
    tools: { components: [{ type: 'application', name: 'imgstow scripts/notices.mjs', version }] },
    component: {
      type: 'application',
      'bom-ref': purl('generic', name, version),
      name,
      version,
      licenses: [{ license: { id: 'AGPL-3.0-only' } }],
      externalReferences: [{ type: 'vcs', url: 'https://github.com/pblumer/imgstow' }],
      ...(target ? { properties: [{ name: 'rust:target', value: target }] } : {}),
    },
  },
  components,
};
const serial = createHash('sha256').update(JSON.stringify(body)).digest('hex');
const bom = {
  bomFormat: body.bomFormat,
  specVersion: body.specVersion,
  serialNumber: `urn:uuid:${serial.slice(0, 8)}-${serial.slice(8, 12)}-5${serial.slice(13, 16)}-8${serial.slice(17, 20)}-${serial.slice(20, 32)}`,
  ...body,
};

mkdirSync(out, { recursive: true });
writeFileSync(join(out, 'THIRD-PARTY-NOTICES.txt'), notices);
writeFileSync(join(out, `${name}.cdx.json`), JSON.stringify(bom, null, 2) + '\n');
console.log(
  `${name}: ${rust.length} crates, ${web.length} web packages${tools.length ? `, ${tools.length} media tool components` : ''}${debian.length ? `, ${debian.length} Debian packages` : ''}; ` +
    `${groups.size} licence texts, ${without.length} crates without one`,
);
