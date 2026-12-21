# M6 exit report (Web & Cloud-ready)

Date: 2026-12-21. The gate from the specification (§15 M6) reads:
> "A cloud profile with test tenants locally or in a test environment, cross-tenant tests, auth and TLS configuration, no real charges or deployment without consent."

Owner decisions for M6 (2026-12-21):
- one PostgreSQL database and role per tenant, and an operator database;
- full PostgreSQL parity;
- a Compose profile as the template and test environment;
- the repository's S3 test server as provided storage;
- tenants may bring their own buckets.

Evidence keys (L1, CI, E2) are defined in [traceability.md](traceability.md).

**Result: the gate is met on Linux, with the limitations stated below.**
- Every criterion has an automated test that runs locally (Arch Linux, PostgreSQL 18, `IMGSTOW_REQUIRE_MEDIA_TOOLS=1`) and in CI.
- The cloud profile runs as a Compose test environment in CI, on native x86_64 and ARM64 runners.
- Nothing was deployed, published or bought.

## Criteria

| Criterion | Evidence | Result |
| --- | --- | --- |
| Cloud profile with test tenants in a test environment | `deploy/cloud` (ADR 0067): the server in cloud mode, PostgreSQL 17, the S3 test server and Caddy. `deploy/cloud/smoke.sh` runs in the CI job `docker` on `ubuntu-24.04` and `ubuntu-24.04-arm`:<br>• starts the profile with random passwords<br>• creates two tenants with provided storage (`tenant.sh`)<br>• signs up each first administrator with the one-time setup link<br>• uploads and imports a photo<br>• backs up a tenant with `pg_dump` and checks the backup<br>In-process: `apps/server/tests/cloud.rs` runs the cloud host against a PostgreSQL test server (CI: `postgres:16` and `postgres:18`) | Met |
| Cross-tenant tests | `apps/server/tests/cloud.rs`:<br>• `tenants_reach_nothing_of_each_other`: every protected route of the route table with the other tenant's ids; sessions, setup tokens, share links and folders across hosts; a bare database connection with the other tenant's role, refused with "permission denied for database"<br>• `many_tenants_at_once_see_only_their_own`: eight tenants at the same time, every pair checked<br>• `provided_storage_keeps_each_tenant_in_its_prefix`: two tenants share a bucket; another prefix is refused<br>• `a_disabled_tenant_is_not_served_and_keeps_its_data`, `an_interrupted_creation_is_never_served_and_can_be_discarded`, `quotas_limit_the_provided_storage`<br>`smoke.sh` repeats the checks through Caddy: sessions, ids, database roles, objects only below the tenant's prefix | Met |
| Auth and TLS configuration | **Auth:**<br>• the accounts and roles of M5 for each tenant, in its own database<br>• a one-time setup link per tenant<br>• hosts without an active tenant all get the same 421<br>**TLS:**<br>• Caddy terminates HTTPS for every tenant host and gets a certificate on demand, only after the cloud host has confirmed an active tenant (`--tls-ask`, a listener the proxy does not route)<br>• `IMGSTOW_TLS` chooses `internal` (test) or `acme`<br>• the smoke checks Secure cookies, HSTS, and that a host without a tenant gets no certificate<br>• the cloud host refuses to listen beyond loopback without a trusted proxy | Met |
| No real charges or deployment without consent | Nothing in M6 creates paid resources, publishes an image or serves a real domain:<br>• the provided storage is the S3 test server, built from a Dockerfile target that is never published<br>• certificates come from Caddy's local authority<br>• `acme` and real providers are documented in the handbook as needing the owner's decision | Met |

Full PostgreSQL parity (owner decision):
- every repository method runs on both databases;
- CI runs the catalog, API and integration suites a second time on PostgreSQL, and the whole browser E2E suite too (110 steps on each);
- backups are `pg_dump` archives with the manifest of ADR 0061 and restore into an empty database;
- the two-person crash test runs on both databases.

At the gate, all tests are green locally and in CI:
- Rust: 415 tests (L1); against PostgreSQL, the API, integration, server and catalog suites run again;
- web unit tests: 96;
- browser E2E: 110 steps, on SQLite and on PostgreSQL (E2).

## Scope delivered

| Spec item | Where | ADR |
| --- | --- | --- |
| Responsive web (UX-08, DEP-04) | Drawer sidebar, overlays for details, touch targets, swipe and long press, uploads from the phone; E2E in phone and tablet viewports | 0062 |
| PostgreSQL catalog (CAT-01, DEP-04) | Queries written once for both dialects, `migrations/postgres`, collation C, one writer by advisory lock, data-directory lock | 0063 |
| PostgreSQL parity, backups | Every repository method; `pg_dump` from one snapshot, `pg_restore` into an empty database in one transaction; `IMGSTOW_DATABASE_URL`, `create-database` | 0063 |
| Tenants (IAM-01.6) | Operator registry, database and role per tenant, routing by host, one-time setup link, `tenant create/list/disable/enable/discard` | 0064 |
| Provided storage and BYOS (STO, DEP-04) | A prefix of the operator's bucket with a key per tenant, one button per library; own buckets on public HTTPS endpoints only | 0065 |
| Quotas (IAM-01.6, STO-03) | Bytes measured at the provider and requests per day per tenant; refused with 507, shown in the settings | 0066 |
| Cloud Compose profile, handbook (DEP-04, SEC-01.1) | `deploy/cloud`, certificates on demand after a question to the cloud host, `tenant.sh`, `smoke.sh`, [cloud.md](../operations/cloud.md) | 0067 |

## Found and fixed during M6

- **A tenant's database refused nobody (step 6).** `REVOKE ALL ON DATABASE … FROM PUBLIC` ran as the operator, which is a member of the tenant's role without `INHERIT` and so not its owner. PostgreSQL only warned, and PUBLIC kept `CONNECT`. Another tenant's role could connect, though it could read no tables.
  - The in-process test missed this, because the migrations that followed the connection were refused instead.
  - The Compose smoke test found it.
  - The operator now revokes as the owner, and the test opens a bare connection (ADR 0064, correction).
- **Removing a half-made tenant removed nothing (step 7).** `DROP DATABASE` needs the owner too, and its errors were ignored. Removal now runs as the owner and reports failures.
  - A tenant is served only once its creation has finished.
  - A failed creation is rolled back.
  - `tenant discard` removes what an interrupted creation left.
- **`tenant quota` crashed when parsing its options (step 6).** Clap rejects `Option<Option<u64>>` at run time. The command line now has tests.
- **pg_restore newer than the server (step 3).** Restoring a dump with pg_restore 18 into PostgreSQL 16 failed (`transaction_timeout`). The restore now checks the versions first, CI pairs matching client and server, and the image carries client 17 for PostgreSQL 17.
- **Races found on the slower PostgreSQL runs (step 3).**
  - Two jobs reported their state only after starting the work.
  - A Takeout extraction outlived its import.
  - A browser test typed a tag while a rating was still being stored.

## Deviations and open items (not blocking the gate)

- **The Compose profile ran only in CI.** Docker on the development machine cannot create bridge networks right now (a kernel update awaits a reboot). The same flow was run there natively against PostgreSQL: the cloud host, the S3 server in serve mode, every `tenant` command, upload, quota and backup.
- **No real hosting.** By the gate and by decision:
  - no domain, ACME account or real provider was used;
  - the server image is not published (M7).
- **Deleting a tenant** is not offered; disabling keeps the data. Removal of a tenant that was served, with its database, folder and objects, is open.
- **Request quotas restart with the host.** They limit floods and are not billing records. Several hosts in front of one provided storage would count separately.
- **Shared process.**
  - All tenants share one process: CPU and memory per tenant are not limited.
  - A panic or memory exhaustion affects all tenants.
- **The operator can read every tenant's database** as its administrator. That is the nature of hosting, and the handbook names it.
- **Possible lost input in the details.** A tag typed while a rating is still being stored may be lost when the details are drawn again. The browser test now waits; the UI behaviour itself is not yet examined.
- **No browser test for "Use the storage of this service".** The API path is covered by `provided_storage_keeps_each_tenant_in_its_prefix` and the smoke.
- **The editor and the map** are not yet arranged for phones (ADR 0062).
- **From earlier milestones, still open:**
  - OIDC and second factors;
  - encrypted backups;
  - RAW unverified;
  - real S3 buckets (QA-03);
  - PhotoKit and the Google Picker;
  - CAT-07 network mounts;
  - installers and bundled media tools (M7);
  - decoder sandboxing;
  - media tools on macOS and Windows CI runners.
