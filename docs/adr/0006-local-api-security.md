# 0006 Local API security: access key, session cookie, request guards

- Status: Accepted; for the server, sign-in with the access key is replaced by accounts (ADR 0054, 2026-12-21); the desktop keeps it
- Date: 2026-12-17
- Requirements: SEC-01.1, IAM-01.1, IAM-01.5, API-01

## Context

Desktop and server expose the same HTTP API on loopback. Any web page in the user's
browser can send requests to `127.0.0.1`, and DNS rebinding can make a foreign origin
resolve to it. The desktop has no user accounts (IAM-01), the family server will get
real accounts in M5.

## Decision

- Bind loopback only; non-loopback addresses are refused by the host (`0.0.0.0` too).
  Remote mode comes with accounts and TLS in M5.
- Bootstrap secret: a 256-bit access key per process start (or `IMGSTOW_ACCESS_KEY`
  from the environment, never argv). The sign-in link carries it in the URL fragment
  (`#key=`), which browsers do not send to servers or log; the UI posts it once and
  removes it from the address bar.
- The key is compared in constant time (SHA-256 digests) and exchanged for an opaque
  session ID in a cookie `imgstow_session` (`HttpOnly`, `SameSite=Strict`, `Path=/`,
  `Secure` configurable for TLS deployments). Sessions are in memory with a 7-day idle timeout and
  end on logout or restart. 10 failed sign-ins per minute → 429.
- Every request: `Host` must be in the allow-list (`127.0.0.1:<port>`,
  `localhost:<port>`), otherwise 421 (DNS rebinding).
- State-changing API calls additionally require `X-Imgstow-Request: 1` (forces a CORS
  preflight that is never answered) and an allowed `Origin`.
- No CORS layer at all. Response headers: CSP (`default-src 'self'`, `script-src 'self'` without
  inline script, inline styles allowed, `object-src 'none'`, `base-uri 'none'`,
  `frame-ancestors 'none'`), `X-Content-Type-Options: nosniff`, `Referrer-Policy:
  no-referrer`, `X-Frame-Options: DENY`, COOP/CORP `same-origin`, `Cache-Control:
  no-store` on API responses. JSON bodies are limited to 64 KiB.
- Errors use one JSON shape; internal details are only logged.

## Alternatives considered

- Bearer token in `localStorage`: readable by any script injected into the UI; the
  cookie is not.
- No authentication on loopback: any local process or web page could read the catalog.
- Desktop IPC only (no HTTP): would fork the API between desktop and browser and break
  the "same API for all clients" principle.

## Consequences

- Cookies are not port-isolated: another site on `127.0.0.1:<other port>` is same-site.
  The custom header, the Origin check and CORP still block it (see threat model T-04).
- A restart signs everyone out (sessions in memory); acceptable for M0.
- Accounts, password hashing, session rotation and TLS remain M5 work.
