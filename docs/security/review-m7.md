# Security review for the beta (M7)

- Date: 2026-12-22
- Version: 0.1.0-beta.0 (`main` after M7 step 3)
- Scope: everything that `v0.1.0-beta.1` ships, namely:
  - the server;
  - the desktop app;
  - the packages and the image;
  - the release workflow.
- Basis: [threat model](threat-model.md) (T-01 to T-51), specification §11 and §14

This review is engineering work by the project, not an external audit.

## Method

1. Automated checks on `main`:
   - `cargo-deny`, which covers advisories, licences, bans and sources;
   - `npm audit` of the web app, all dependencies included, and of the E2E suite;
   - the pinned third-party actions in both workflows.
2. Every threat of the threat model was re-read against the code and the tests it names. Statuses that no longer held were corrected.
3. The surfaces new in M7 were read line by line: `--self-test`, the media tool search, `release.yml`, the packages, `scripts/notices.mjs`.
4. Data-loss risks were examined in the tests that M7 added: the exit scenario and the crash tests of M6.

## Results of the automated checks

| Check | Result |
| --- | --- |
| cargo-deny (advisories, licences, bans, sources) | Passed (CI job `dependencies`) |
| npm audit, web app (runtime and build) | 0 vulnerabilities |
| npm audit, E2E suite | 0 vulnerabilities |
| Third-party actions | Pinned by commit in `ci.yml` and `release.yml` |

## Findings and what was done

| # | Finding | Severity | Done |
| --- | --- | --- | --- |
| 1 | Edits were not exported: anyone leaving or moving installation would have lost them | High (data loss) | Fixed in M7 step 3; the exit scenario test guards it |
| 2 | A second quick change of one's own came back as a conflict with oneself; a tag added right after the stars was not saved | Medium (lost change) | Fixed in M7 step 1; E2E with forced timing |
| 3 | An import started right after its plan could be refused as "busy" | Low | Fixed in M7 step 1 |
| 4 | T-11: on Windows, escaping a folder through a junction was not tested; junctions need no privilege | Medium (untested path) | Test `junctions_neither_lead_out_of_the_root_nor_are_walked` on Windows in CI |
| 5 | T-17 still assumed a server on loopback only; since remote mode, requests are rate-limited only for sign-in, setup, password changes and share links | Medium (DoS) | Status corrected; `server.md` requires a reverse proxy with rate limits for internet exposure. A rate limit in imgstow itself is left for after the beta |
| 6 | T-46 named the cloud profile's credentials and TLS as open, though M6 had closed them | Documentation | Status corrected (per-tenant roles, internal network) |
| 7 | Release artefacts are unsigned | Medium (supply chain) | T-51: built from the tag in CI, `SHA256SUMS`, draft only, the owner publishes; signing needs certificates (owner decision) |
| 8 | Crates without a licence file had no notice text in the image | Licence compliance | ADR 0070: standard text with authors, or a stop |
| 9 | `release.yml` put `github.actor` into a shell command | Hygiene | Passed through an environment variable; no other event data reaches a shell |

## New surfaces of M7

- **`--self-test`**:
  - binds to loopback on a random port;
  - uses a fresh data folder in the temp directory and removes it afterwards;
  - writes only the report file it is given;
  - takes no input from the network.
- **Media tool search** (ADR 0069): the bundled folder, the per-user data folder, `PATH`, then Homebrew's and winget's folders. Each of these is writable only by the user or an administrator, who could just as well change `PATH`. This is no new trust (T-51).
- **`release.yml`**:
  - Jobs read by default.
  - `packages: write` only in the image jobs, and the push runs only for a tag.
  - `contents: write` only in the draft job.
  - Pull requests from forks get a read-only token.
  - Tag and version are compared before anything is built.
  - The release is a draft and is never published by the workflow.
- **Packages**: nothing setuid, no services started at installation, no post-install scripts of our own. The .deb and the Arch package depend on the distribution's media tools instead of bundling them.

## Known residual risks (for the release notes)

None of these blocks the beta. Each is documented where it is decided.

| Risk | Where |
| --- | --- |
| No code signing and no notarization: SmartScreen and Gatekeeper warn | T-51, ADR 0069 |
| No general rate limit in imgstow: an internet-facing server needs a proxy that limits requests (after the beta: limit per client address, ADR 0071) | T-17, `server.md` |
| Media tools run with the user's privileges, without a sandbox; RAW decoding uses LibRaw | T-14, T-16 |
| No second factor for accounts; an account can be locked for 15 minutes by anyone who knows its name | T-38 |
| Catalog, caches and backups are not encrypted by imgstow | T-34, T-45 |
| Exports hold absolute paths and GPS positions; a full export holds every photo | T-26 |
| Each account's own stars, the edit history and unedited variants are not exported | `export-v1.md` |
| One cloud process serves many tenants: CPU and memory are not limited per tenant | T-47, T-49 |
| macOS network mounts and mapped Windows drives are not recognised as such (after the beta: recognised, ADR 0075) | T-18 |

## Checked again in step 7

Before the tag, the changes since step 4 were reviewed:
- **`imgstow-desktop --check-backup` and `--restore`** (step 5):
  - They are started by the user on their own machine, on folders the user names.
  - They read the backup and check it exactly as `imgstow-server` does.
  - They write only into a data folder that holds no catalog, and they open no network connection.
  - A wrong or changed backup is refused before anything is copied. The test covers a folder that is not a backup and a restore over an existing catalog.
- **Translated error messages** (step 6): the server's message is shown as before, now after a translated sentence. Nothing new is shown or sent.
- **Fixes of the walk-through** (step 6): display only.

`npm audit` finds nothing. `cargo-deny` passed in CI, and no GitHub issue is open. The list of residual risks above is unchanged; the release notes carry it.

## Conclusion

No known critical security issue or data-loss bug remains open. The two data-loss bugs found during M7 (findings 1 and 2) are fixed and tested. The release checklist item "No known critical security or data-loss bugs" is closed again in step 7, after the last changes.
