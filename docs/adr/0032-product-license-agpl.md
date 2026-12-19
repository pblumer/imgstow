# 0032 Product license: AGPL-3.0

- Status: Accepted
- Date: 2026-12-19
- Requirements: LEG-01, LEG-02
- Supersedes: the "no product license" decision of ADR 0009

## Context

ADR 0009 left the product license to the owner. The repository is public; without a
license all rights were reserved. On 2026-12-19 the owner chose the GNU Affero General
Public License, version 3.

## Decision

- imgstow is licensed under **AGPL-3.0-only** (`LICENSE`, the unmodified text from the
  FSF). The workspace sets `license = "AGPL-3.0-only"` for every crate; the web app,
  the E2E package and the desktop bundle declare the same.
- "Only" follows the owner's choice of version 3; a move to "or later" would be a new
  decision.
- **Section 13 (network use):** the web UI links to the source (Settings, «Source
  code»). Whoever runs a modified version as a service must point that link to the
  source of their version.
- **Dependencies:** the allow-list of ADR 0009 stays (permissive licenses and MPL-2.0),
  all compatible with AGPL-3.0. Taking in GPL- or AGPL-licensed code or crates is now
  possible in principle, but still needs a decision per case (license inventory).
- Native tools stay separate programs (ADR 0003); their distribution review (LGPL/GPL
  builds, codec patents) is unchanged.
- External contributions are accepted under the same license (inbound = outbound);
  no contributor license agreement.

## Consequences

- Copies, forks and services built on imgstow must keep the license and provide the
  source to their users, including users over a network.
- In the desktop app, links to other origins do not open inside the window (ADR 0011
  navigation rule); the link is mainly for the browser UI, the license file ships with
  the bundle.
