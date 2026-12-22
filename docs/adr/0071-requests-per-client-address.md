# 0071 Requests per client address

- Status: Accepted
- Date: 2026-12-22
- Requirements: IAM-01.5 (rate limits), SEC-01.1 (remote access), DEP-02 (family server)
- Builds on: ADR 0054 (limits on failed sign-ins), ADR 0058 (remote mode, trusted proxy), ADR 0064 (cloud tenants)
- Threat: T-17 (request floods)

## Context

Since remote mode (M5), other machines can reach the server. imgstow limited only failed attempts: wrong passwords, setup tokens, access keys and share links (ADR 0054, ADR 0057). Every other request was answered as often as anyone asked. The M7 security review left a general limit for after the beta and required a reverse proxy that limits requests (`server.md`).

A proxy is the better place against floods from many addresses. But many family servers run behind a plain Caddy, which has no rate limit without a plugin. One script on one machine could still keep the server busy.

## Decision

The outer guard limits requests per client address with a token bucket (`crates/api/src/request_limit.rs`).

- **Default**: 3000 requests a minute (50 a second on average), 1000 at once after a quiet while. A browser scrolling a large library asks for many thumbnails quickly, and a household behind one router shares one address.
- **Setting**: `--request-limit <per minute>` (`IMGSTOW_REQUEST_LIMIT`), for `imgstow-server` and `imgstow-server cloud`. The burst is a third of the rate. `0` turns the limit off, for an operator whose proxy limits requests itself.
- **Where it applies**: only in remote mode, that is with `--public-url`, and for each tenant of the cloud profile. A server on loopback and the desktop app have no limit.
- **Who counts**:
  - The client address is the same one the sign-in limits use: the peer, or behind a trusted proxy the last address the proxy added to `X-Forwarded-For` (ADR 0058).
  - An IPv6 client counts per /64 network, since one machine usually holds a whole /64. An IPv4 address mapped into IPv6 counts as itself.
  - Clients on loopback are never limited, so health checks from inside the container always answer. Without a known peer (only in tests) nothing is limited.
- **The answer**: `429` with code `too_many_requests` and `Retry-After` in whole seconds, plus the usual protective headers. It comes before any other check, so a refused request costs no lookup.
- **Memory**: at most 10'000 addresses. Past that, full buckets are dropped first, then the quietest address.
- **Web UI**: the code `too_many_requests` has its own sentence in German.

## Consequences

- One machine can no longer keep the server busy with requests. Expensive work (thumbnails, scans, exports) was already bounded by worker counts; the limit bounds how many requests reach it.
- A flood from many addresses is not stopped: that remains the job of the network and the proxy in front of the server (`server.md`).
- People behind one address share the bucket. A very large household or a school could reach it; the operator raises the limit.
- Buckets are in memory, per process and per tenant. A restart refills them.
- The limits on failed attempts stay as they are and count separately.
