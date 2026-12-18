# Browser end-to-end tests

Playwright tests of the web interface against a real `imgstow-server` (QA-04,
ADR 0019). Each spec file starts its own server on a random loopback port with a
fresh data folder and a copy of `tests/fixtures/media` in a fixed layout (see
`support/server.ts`), signs in with the link the server prints and checks that
originals stay byte- and time-identical.

```sh
# once: the web UI (embedded by the server) and the server binary
(cd ../../apps/web && npm ci && npm run build)
cargo build -p imgstow-server

npm ci
npx playwright install chromium   # or set IMGSTOW_E2E_CHROMIUM to a system Chromium
npx playwright test               # all specs
npx playwright test specs/04-import.spec.ts --headed
npx playwright show-trace test-results/<test>/trace.zip   # after a failure
```

`IMGSTOW_SERVER_BIN` selects another server binary (default: `target/debug/imgstow-server`).
With libvips and FFmpeg installed, thumbnails are rendered as in production; the
tests do not depend on them.

| Spec | Covers |
| --- | --- |
| `01-first-start` | sign-in link, onboarding, scan, real folder tree, details, originals unchanged |
| `02-organize` | rating, favourite, tags, filters, albums, smart albums |
| `03-trash` | move to trash, restore, identical media resolved by decision |
| `04-import` | managed folder, preview with duplicates, copy and verify, source only read |
| `05-export` | library folder refused as target, export folder with verified checksums |
| `06-access-and-offline` | sign-in required, wrong key, media-root allow-list, folder offline and back |

Not covered here: desktop (Tauri) E2E, catalog migration through the UI (Rust tests),
remote providers (M4), non-destructive edits (M2).
