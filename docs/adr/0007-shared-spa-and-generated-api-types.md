# 0007 One Svelte SPA for desktop and browser; API types generated from OpenAPI

- Status: Accepted
- Date: 2026-12-17
- Requirements: UX-01, UX-05, API-01, DEP-04

## Context

The same user interface must run in the Tauri WebView and in a browser, talk only to
the public API and stay in sync with it.

## Decision

- Svelte 5 (runes) + TypeScript strict + Vite, one SPA in `apps/web`, no SSR. Exact
  dependency versions, `package-lock.json` committed, Node ≥ 22.12.
- The API crate embeds `apps/web/dist` with rust-embed (release builds embed at compile
  time; a notice page is served if the UI was not built). Desktop and server serve the
  UI from the same origin as the API, which keeps CSP and cookies simple.
- The OpenAPI 3.1 document is generated from the Rust code (utoipa) and committed at
  `docs/api/openapi.json`; a Rust test fails on drift. TypeScript types are generated
  from that file by `apps/web/scripts/gen-api-types.mjs`; `npm run check:api` fails
  on drift.
- Native capabilities (folder dialog) are reached through a narrow platform module that
  calls Tauri only when running inside it; the browser build shows a path field instead.
- i18n from day one with typed message keys (en, de-CH); settings stored locally and
  validated field by field with a safe fallback.

## Alternatives considered

- openapi-typescript: required TypeScript 5 at the time; the own generator covers the
  schema subset utoipa emits in about 100 lines.
- React/Vue: no requirement favours them; Svelte gives small bundles (96 KB JS) and
  simple reactivity.
- TypeScript 7: typescript-eslint 8.76 supports < 6.1, so TypeScript 6.0 is pinned.

## Consequences

- API changes need `IMGSTOW_UPDATE_OPENAPI=1 cargo test -p imgstow-api --test openapi`
  and `npm run gen:api`; CI checks both.
- The own generator must be extended when the API uses new schema features.
