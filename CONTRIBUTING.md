# Contributing

imgstow is developed against a binding specification
([docs/prompts/imgstow-implementation.md](docs/prompts/imgstow-implementation.md)). Read
it and the [development program](docs/planning/development-program.md) before larger
changes.

## Ground rules

- **Originals are sacred.** No change may write, move or delete user media unless a
  requirement asks for it explicitly, with verification and a recovery path. Tests
  check originals byte for byte.
- **No fake functionality.** No empty handlers, silent successes, mock data in
  production paths or controls without a function. Mark gaps as gaps.
- **Business logic lives in `crates/application`.** Not in HTTP handlers, Tauri
  commands, Svelte components or adapters (ADR 0001).
- **Decisions are ADRs.** Add one under `docs/adr/` for choices with alternatives.
- **Dependencies are justified and pinned.** Note purpose, license and alternatives;
  update the [license inventory](docs/legal/license-inventory.md); `cargo-deny` must
  pass.
- English for code, comments, docs and API. The UI is in English and German
  (Switzerland): every message key needs both.

## Workflow

1. Work on a branch in small, coherent commits (Conventional Commits style:
   `feat(scope): …`, `fix: …`, `docs: …`).
2. Before pushing, run the checks from the [README](README.md#tests-and-checks).
3. Update the status in `docs/planning/development-program.md` and
   `docs/planning/traceability.md`. Use "Verified" only with test evidence.
4. API changes: regenerate `docs/api/openapi.json` and `apps/web/src/lib/api-types.ts`.
   An addition clients may rely on raises `API_REVISION` in `crates/api/src/routes.rs`
   and in `apps/web/src/lib/api.ts`; a breaking change needs a new `/api/v<n>` (ADR 0059).
5. Schema changes: add a new migration and never edit a released one. Add a test for
   any backfill.

## Test media

Only synthetic or clearly licensed media go into the repository
(`tests/fixtures/generate.py`). Never commit personal photos.
