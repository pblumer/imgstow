# 0059 API compatibility and servers in the desktop

- Status: Accepted
- Date: 2026-12-21
- Requirements: API-04 (server/client API compatibility), DEP-03 (hybrid: local and remote libraries in one client), DEP-02 (server and clients negotiate API compatibility)
- Builds on: ADR 0006 (desktop host and capabilities), ADR 0054 (accounts), ADR 0058 (remote mode and TLS)
- Owner decision (2026-12-21): a server opens in a window of its own

## Context

The desktop should reach the family server next to its local libraries. This must:
- make clear at all times which context a window shows;
- never move private media to the server on its own;
- not pretend that changes are possible while the server cannot be reached.

Clients and servers of different versions must notice when they do not fit and say so plainly.

## Decision

**Versions.** Breaking changes get a new path prefix (`/api/v2`), as before.
- Within a major version, `API_REVISION` grows with every endpoint or field a client may rely on. Revisions only add.
- `GET /api/v1/health` (public) names `api_versions` (majors served) and `api_revision`.
- Clients send `X-Imgstow-Api: <major>.<revision>` with every request. The server refuses an unknown major or a newer revision with 400 `incompatible_client` and a message that says which side to update.
- Health always answers, so that any client can read what is offered.
- The web UI checks health first at start. A page that does not fit (a cached page from another server version) shows a message and a reload button instead of failing somewhere.

**Servers in the desktop.** The desktop keeps a list of servers (`servers.json` in its data directory: name and address).
- Addresses are `https://host[:port]`; `http://` is allowed only for this machine (loopback).
- Before saving or opening, the desktop asks the server's health over rustls, with the system's certificate authorities. It tells apart:
  - no answer;
  - an untrusted certificate;
  - something that is not imgstow;
  - a server without the desktop's API major.
- A server opens in a window of its own (`server-<id>`) with the server's web UI, its name and host in the title, and the host as a badge in the top bar.
- The window has no native capability. The capability of the main window names that window only.
- Navigation is limited to the server's origin. People sign in there with their account; the desktop stores no passwords.
- Nothing passes between a server window and the local libraries. Media move only through export and import that people start themselves.

**Lost connection.** When a request finds no server after the app has loaded, the web UI:
- shows a banner;
- keeps what is loaded visible;
- refuses every change (`can()` is false, so editing controls are disabled);
- asks the server's health every 5 seconds, and lifts the banner when it answers.

There is no offline writing to a server: the spec allows shared changes offline only with proven synchronisation.

## Alternatives considered

- **All libraries in one window**: the local service would become a client of the server, passing on sessions, media and events, with an offline cache. It is more convenient, but much larger and riskier: one window would mix two trust boundaries. The owner chose separate windows.
- **The local page calling the server directly** (CORS): it would weaken the Origin and cookie guards (`SameSite=Strict`) and the page's CSP.
- **Revision as a date or semver of the product**: product versions change for reasons the API does not see. A counter of additions says exactly what a client can rely on.

## Consequences

- Tests:
  - `crates/api/tests/remote.rs` (`clients_needing_a_newer_api_are_refused_plainly`);
  - `apps/server/tests/probe.rs`: TLS with the test authority, an untrusted certificate, loopback HTTP, not imgstow, another API, no answer;
  - unit tests of addresses and of the server list;
  - vitest (header, `serverFits`, reachability);
  - E2E `21-connection` (read-only while the server is lost, recovery, the message of a page that does not fit);
  - the desktop smoke test (server list over IPC, plain HTTP to another machine refused, the settings section).
- Whoever adds to the API raises `API_REVISION` (`crates/api/src/routes.rs`) and `API_REVISION` in `apps/web/src/lib/api.ts` (CONTRIBUTING).
- A server with a certificate the system does not trust (self-signed) cannot be opened. That is on purpose; the guide recommends Let's Encrypt or a local authority installed in the system.
- Offline copies of server media for the desktop remain open (STO-03, offline caches).
