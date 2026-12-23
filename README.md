# imgstow

*Your photos. Your storage. Your freedom.*

imgstow is a desktop-first photo and video library with a flexible storage model. It
runs as a desktop app (Tauri), as a headless server for a household, and in the browser.
All of them use the same Rust core, the same HTTP API and the same Svelte interface.

> **Status: beta, 0.1.0-beta.2** ([release notes](docs/release/notes-0.1.0-beta.2.md),
> [test report](docs/release/test-report-0.1.0-beta.2.md)). Not ready yet for photos you
> have no other copy of. imgstow references and imports folders,
> NAS shares and S3 buckets, organises, searches, edits and exports photos and videos,
> serves a household with accounts and share links, and runs as a cloud profile for
> many households (a local test environment; nothing is hosted for real). The exit
> reports of [M1](docs/planning/m1-exit-report.md) to [M6](docs/planning/m6-exit-report.md)
> record what was verified.
>
> - **Use it:** [user manual](docs/manual/en.md) ([Deutsch](docs/manual/de.md)), and the [capability matrix](docs/manual/capabilities.md) per platform and operating model.
> - **Install it:** packages for Linux, plus an early beta on Windows and macOS that is unsigned; the Windows installer brings its media tools from 0.1.0-beta.3 on, on macOS you install them yourself ([install guide](docs/operations/desktop.md)). The server runs as a binary or Docker image ([server guide](docs/operations/server.md)).
> - **Status:** the [release checklist](docs/release/checklist.md) and the [development program](docs/planning/development-program.md).

## What works today

- Reference existing folders without copying. imgstow never writes, moves or deletes
  the files in them.
- Import from a folder or memory card into a managed folder, organized by capture date.
  A preview comes first. Every file is verified by checksum before it appears, and an
  interrupted import can be continued. Sources are only read.
- Import folders exported from Apple Photos (or any folder with XMP sidecars): the
  sidecars come along with their time, place, title and keywords, and Live Photos stay
  paired.
- Import a full imgstow export into another library or machine: the originals are
  checked against its manifest and its ratings, tags and albums follow.
- Import a Google Takeout export: its archives (in several parts) or an extracted
  folder. Archives are extracted safely; capture time, place and description come from
  the JSON files where the file has none, and albums and favourites come along.
- Ratings, favourites, picks, hierarchical tags, albums, smart albums and a trash.
- Search by any part of a file or folder name, tag, album, camera or lens, ignoring
  case and accents, combined with every filter.
- Export of the organisation (ratings, tags, albums, capture time, locations with
  checksums) as JSON, CSV and one XMP sidecar per file, in a documented format. An
  export can be applied to another library: photos are found by their content, also
  after renames, and the organisation is added after a preview. A full export also
  copies every original, verified by checksum.
- Identical media (same checksum) side by side: keep one, the others go to the trash
  with their rating, tags and albums carried over; or mark copies as intended.
  Removing media changes the catalog only; files stay on disk.
- Incremental, cancellable scans with a list of problems per file. Offline drives keep
  their entries, which show as unavailable.
- Metadata from EXIF (kamadak-exif), libvips and ffprobe. Each capture time records its
  source and UTC offset. Title, description, creator, keywords and stars from XMP,
  IPTC and XMP sidecars (Lightroom, darktable, digiKam), read only.
- Thumbnails via libvips (photos, HEIC/AVIF) and FFmpeg (video posters), cached on disk.
- Timeline and real folder tree, a virtualized grid with keyboard navigation, and a
  details panel.
- A viewer with full screen, zoom, filmstrip, slideshow, two media side by side and
  video playback.
- A non-destructive photo editor: crop, straighten, light, colour, curves, details and
  vignette, with a live histogram, before/after, undo and redo across restarts, and
  several variants per photo. Presets can be shared as files and applied to many photos.
- Export of edited photos as JPEG, PNG, TIFF or WebP (size, quality, 16 bit, sRGB, GPS
  removable); originals are never written.
- Ratings, flags and tags are kept in XMP sidecars of managed folders, merged with what
  other programs wrote.
- Similar photos (bursts, small edits) by perceptual hash, and a map of the photos with a
  position: offline by default, OpenStreetMap or swisstopo only after you choose one.
- English and German (Switzerland). Light, dark and system themes.
- API on loopback, or for other machines over HTTPS with built-in TLS or behind a reverse
  proxy; a session cookie, Host/Origin checks and OpenAPI 3.1. A server image for x86_64
  and ARM64 and a Compose example with Caddy ([server guide](docs/operations/server.md)).
- Checked backups of the catalog from the settings, and an offline restore into a new
  installation that compares hashes and row counts, also from the desktop app
  ([backup guide](docs/operations/backup.md)).
- S3 and S3-compatible buckets: cataloged read-only or as managed storage, with the key
  kept on the machine that reads it. Media move or copy between folders and buckets,
  verified, and pinned media stay viewable while their storage is away.
- Video: trim, mute and convert, Live Photos and Motion Photos played with their photo.
- A server for a household: accounts, roles per library (viewer, editor, administrator),
  each person's own stars and favourites, links that share an album,
  and several people working at once without overwriting each other.
- A cloud profile for many households: a PostgreSQL database and a storage prefix per
  household, provided storage with quotas, and a Compose test environment with HTTPS
  ([cloud guide](docs/operations/cloud.md); nothing is hosted for real).
- Edits travel with exports, and a whole library moves into a new installation; an
  automated test does this on every change.
- Packages: Arch Linux, .deb, and an early beta on Windows (MSI) and macOS (DMG), each
  installed and tested in CI, with licence notices and an SBOM.

## Requirements

| Tool | Version used | Needed for |
| --- | --- | --- |
| Rust | 1.100.1 (pinned in `rust-toolchain.toml`; rustup installs it) | everything |
| Node.js | ≥ 22.12 | the web UI |
| libvips CLI (`vipsthumbnail`, `vipsheader`) with HEIF support | 8.19 | photo metadata and thumbnails |
| FFmpeg (`ffmpeg`, `ffprobe`) | 9.1 | video metadata and posters |
| LibRaw | 0.22 | RAW via libvips (unverified) |
| WebKitGTK 4.1 (Linux only) | 2.54 | the desktop app |

On Arch Linux:

```sh
pacman -S --needed rustup nodejs npm libvips libheif libraw ffmpeg webkit2gtk-4.1
```

Without the media tools imgstow still runs: files are cataloged, and thumbnails and
details show that a tool is missing.

## Build and run

```sh
# 1. Web UI (embedded into the binaries)
cd apps/web && npm ci && npm run build && cd ../..

# 2a. Headless server: on its first start it prints a setup link for the first
#     administrator (a one-time token in the URL fragment); then people sign in
#     with their accounts
cargo run -p imgstow-server -- --data-dir ./data --media-root ~/Pictures

# 2b. Desktop app (Linux; Windows and macOS are built and self-tested in CI, early beta)
cargo run -p imgstow-desktop
```

Server options: `--bind` (default `127.0.0.1:8787`; other addresses need `--public-url`
with `--tls-cert`/`--tls-key` or `--trusted-proxy`, see the
[server guide](docs/operations/server.md) and ADR 0058), `--request-limit` (requests per
client address and minute in remote mode, default 3000, 0 to leave it to the proxy;
ADR 0071), a repeatable
`--media-root` (folders that libraries may reference), `--tools-dir` (bundled media
tools), `--scan-workers` and `--thumbnail-workers` (parallel work; default from the CPU
count), `--cache-size-mb` (thumbnail cache budget, default 4096, 0 for no limit),
`--originals-cache-mb` (copies of S3 originals, default 2048), `--s3-public-endpoints-only`
and `--s3-allow-http` (which S3 endpoints may be reached, ADR 0047), and
`IMGSTOW_SETUP_TOKEN` (a fixed setup token for the first administrator, read from the
environment only; ADR 0054). Each library has its own members as viewer, editor or
administrator (ADR 0055); the creator manages them under "People in this library" in
the settings. Stars and favourites are personal per account; the XMP sidecars keep the
library's shared marks (ADR 0056). Library administrators can share an album with
people without an account through a link that ends and can be revoked (ADR 0057).
The desktop app has no accounts; it opens servers in windows of their own (settings,
"Servers", ADR 0059). Clients and server check that their API fits. The settings show
the limits and runtime metrics under "Performance".

UI development with hot reload: start the server as above, then run `npm run dev` in
`apps/web`. Vite proxies `/api` to `127.0.0.1:8787`.

## Tests and checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
IMGSTOW_REQUIRE_MEDIA_TOOLS=1 cargo test --workspace   # fails instead of skipping without media tools
# The catalog tests on PostgreSQL as well (a throw-away server from the installed pg_ctl, ADR 0063)
scripts/with-postgres.sh cargo test -p imgstow-catalog
IMGSTOW_TEST_CATALOG=postgres scripts/with-postgres.sh cargo test -p imgstow-api -p imgstow-integration-tests
# The browser E2E suite with every catalog in PostgreSQL (after building as in tests/e2e/README.md)
scripts/with-postgres.sh sh -c 'cd tests/e2e && IMGSTOW_E2E_POSTGRES="$IMGSTOW_TEST_POSTGRES" npx playwright test'

cd apps/web
npm run check && npm run lint && npm test && npm run check:api && npm run build

# Browser end-to-end tests (needs the web build above and the server binary)
cargo build -p imgstow-server
cd tests/e2e && npm ci && npx playwright install chromium && npx playwright test

# Desktop smoke test (Linux; needs tauri-driver and WebKitWebDriver, e.g. Ubuntu's
# webkit2gtk-driver; no npm packages)
cargo build -p imgstow-desktop
xvfb-run -a node tests/desktop/smoke.mjs

# Benchmarks with 100'000 generated files (release build; results in poc-results.md)
cargo build --release -p imgstow-server
node tests/benchmarks/real-files.mjs --count 100000   # scan, rescan, memory, search, warm start
node tests/benchmarks/scroll.mjs --count 100000       # scrolling with real thumbnails (needs tests/e2e set up)
```

After an API change, regenerate the OpenAPI document and the TypeScript types:
`IMGSTOW_UPDATE_OPENAPI=1 cargo test -p imgstow-api --test openapi`, then
`npm run gen:api` in `apps/web`. CI (`.github/workflows/ci.yml`) runs all of the above
on Arch Linux with real media tools, the core tests on macOS and Windows, the browser
end-to-end tests and the desktop smoke test on Ubuntu, and `cargo-deny`. See
`tests/e2e/README.md`.

## Repository layout

```text
crates/domain        IDs, paths, capture time, formats (no I/O)
crates/application   use cases, ports, scan, thumbnails
crates/catalog       SQLite adapter (sqlx), migrations in migrations/sqlite
crates/storage       file system adapter (read-only, confined)
crates/metadata      EXIF, vipsheader, ffprobe, subprocess runner
crates/media         thumbnails via vipsthumbnail and ffmpeg
crates/api           HTTP API (axum), auth, OpenAPI, embedded UI
apps/server          headless binary and the shared host wiring
apps/desktop         Tauri 2 host
apps/web             Svelte 5 + TypeScript SPA
deploy/docker        server image (Dockerfile, smoke test); deploy/compose: Compose with Caddy
deploy/cloud         cloud profile test environment: tenants, PostgreSQL, S3 test server, Caddy
tests/integration    end-to-end tests with real adapters; tests/fixtures: synthetic media
tests/e2e            browser end-to-end tests (Playwright) against the real server
tests/desktop        desktop smoke test over WebDriver (tauri-driver)
tests/benchmarks     scan, start, search and scrolling benchmarks with generated files
docs/                specification, planning, architecture, ADRs, security, design, legal
```

## Documentation

- [Specification](docs/prompts/imgstow-implementation.md) (source of all requirements,
  unchanged)
- [Development program](docs/planning/development-program.md),
  [traceability matrix](docs/planning/traceability.md),
  [PoC results](docs/planning/poc-results.md), [handoff notes](docs/planning/HANDOFF.md)
- [Architecture overview](docs/architecture/overview.md),
  [data model](docs/architecture/data-model.md), [ADRs](docs/adr/README.md)
- [Threat model](docs/security/threat-model.md), [security review M7](docs/security/review-m7.md), [security policy](SECURITY.md)
- [Installing the desktop app](docs/operations/desktop.md) (Linux packages, Windows and macOS early beta, media tools)
- [Running the server](docs/operations/server.md) (remote mode, TLS, Docker, updates)
- [Backup and restore](docs/operations/backup.md) (what a backup holds, 3-2-1, restoring on another machine)
- [Design concept and wireframes](docs/design/design-concept.md)
- [License inventory](docs/legal/license-inventory.md),
  [API (OpenAPI 3.1)](docs/api/openapi.json)
- [Contributing](CONTRIBUTING.md)

## License

imgstow is free software under the [GNU Affero General Public License, version 3](LICENSE)
(`AGPL-3.0-only`). If you run a modified version as a network service, its users must
be able to get its source code (section 13); the web UI links to the source. Third-party
components keep their own licenses, listed in the
[license inventory](docs/legal/license-inventory.md).
