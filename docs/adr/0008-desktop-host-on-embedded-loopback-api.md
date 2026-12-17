# 0008 Desktop host loads the embedded loopback API

- Status: Accepted
- Date: 2026-12-17
- Requirements: DEP-01, SEC-01.1, SEC-01.2, API-03

## Context

The desktop app must work without a separate server, use the system WebView (Tauri 2)
with least privilege, and share the core and the UI with the server.

## Decision

- `apps/desktop` starts the same host wiring as `imgstow-server` (`imgstow_server::start`)
  on `127.0.0.1:0` (random port) with `FolderPolicy::AnyLocalFolder` and the data
  directory in the OS app data folder. A fresh access key per start.
- The window is created at runtime with the sign-in URL (key in the fragment); it signs
  in by itself. Navigation is restricted to that origin; external links are not
  opened inside the privileged WebView.
- The only IPC command is `select_folder` (native dialog via tauri-plugin-dialog),
  declared in `build.rs` and granted by `capabilities/main.json` to
  `http://127.0.0.1:*` only (`local: false`). No shell, file system or HTTP plugins.
- The CSP comes from the API responses; Tauri's own asset protocol is not used.
- On exit the host is shut down gracefully.

## Alternatives considered

- Tauri commands for every API call: duplicates the HTTP API and puts logic into
  commands, against ARC-03.
- A custom URI scheme serving the SPA plus IPC: no shared origin with the API, cookies
  and CSP get harder, and the browser path would differ.

## Consequences

- Other local processes of the same user can reach the port but need the key.
- The bundle identifier `imgstow.desktop` is provisional (product decision); installers,
  signing and Windows/macOS runs are open (M7).
