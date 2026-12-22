# Test report: imgstow 0.1.0-beta.2

Date: 2026-12-22. Source: `main` after the request limit (PR #85, `0ca971c`), plus the version change. The tag builds the same tree again in CI before anything is published.

0.1.0-beta.2 differs from 0.1.0-beta.1 only in the limit on requests per client address (ADR 0071). Everything else in the [test report of 0.1.0-beta.1](test-report-0.1.0-beta.1.md) still applies: benchmarks, data integrity, crash recovery, storage and import contracts, and the release checklist. Nothing in the catalog, the export format or the media handling changed, so those tests were run again but not extended.

## What changed and how it was tested

| Change | Tests |
| --- | --- |
| Token bucket per client address: burst, steady rate, refill up to the burst | `request_limit.rs`: `a_burst_then_the_steady_rate` |
| IPv6 per /64 network; an IPv4 address mapped into IPv6 counts as itself | `an_ipv6_network_shares_one_bucket` |
| At most 10'000 addresses in memory | `many_addresses_stay_bounded` |
| The router: `429 too_many_requests` with `Retry-After` and protective headers; another address and each client behind the trusted proxy have their own bucket; a forged `X-Forwarded-For` buys no new bucket; loopback is never limited; `None` turns it off | `crates/api/tests/remote.rs`: `each_client_address_has_its_own_request_limit` |
| `--request-limit` reaches the server | Real binary with `--trusted-proxy 127.0.0.1 --request-limit 6`: 200, 200, 429 with `Retry-After: 10`; another forwarded client 200; loopback 200 |
| German sentence for `too_many_requests` | `i18n.test.ts` |

## Results

| Suite | Result |
| --- | --- |
| Rust, every test with the media tools required (Arch Linux) | 423 passed, 1 ignored (the 100'000-file benchmark) |
| Web unit tests | 99 passed; `svelte-check` and ESLint clean |
| CI of PR #85: Arch Linux, Windows, Playwright E2E on SQLite and PostgreSQL, desktop E2E, Docker x86_64 and arm64, notices and SBOM, cargo-deny | Passed |
| CI on macOS 15 | Passed in the push run of the same commit; the pull-request run got no macOS runner from GitHub twice |

## Blockers and deviations

The same as for 0.1.0-beta.1: the artefacts are not signed (no certificates), and Windows and macOS do not bundle the media tools.
