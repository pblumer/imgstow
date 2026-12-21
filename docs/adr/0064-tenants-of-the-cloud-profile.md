# 0064 Tenants of the cloud profile

- Status: Accepted
- Date: 2026-12-21
- Requirements: IAM-01.6 (strict tenant scoping), DEP-04 (cloud profile with isolated tenants)
- Builds on: ADR 0054 (accounts), ADR 0055 (roles per library), ADR 0058 (remote mode), ADR 0063 (PostgreSQL catalog)

## Context

The cloud profile serves many households from one installation. The specification asks for isolated tenants and strict tenant scoping on the API, the catalog and the storage. It also asks for per-tenant jobs, storage and quotas, and for no deduplication across tenants that could reveal what another tenant holds. The operator must not gain uncontrolled access between tenants.

On 2026-12-21 the owner decided on one PostgreSQL database and one role per tenant, plus an operator database.

Everything imgstow keeps is already scoped to one application (`App`):
- the catalog with accounts, sessions, share links and the audit log;
- the event streams;
- the jobs;
- the thumbnail and originals caches;
- the S3 credentials.

## Decision

**A tenant is an application of its own.** The cloud host (`imgstow-server cloud`) opens one `App` per tenant. Each `App` has:
- its catalog in the tenant's database;
- its data folder `tenants/<slug>/data` for caches, uploads and S3 credentials;
- its own router with its own security state (sessions, rate limits, setup token).

No tenant id runs through the code, so no query or handler can forget it. Separation is structural: no code path leads from one tenant's application to another's data.

**Requests go to the tenant of their `Host`.** An outer router finds the tenant by its registered host name and hands the request to that tenant's router. That router checks host and origin again, against `https://<host>`.

Any host without an active tenant gets the same answer, 421 "no imgstow at this address". This covers unknown, disabled and never-existing tenants, and the bare server address, so the answer does not say whether a tenant exists.

Tenants open on their first request. The registry is read again every 15 seconds: new tenants then become reachable, and tenants that are disabled or gone stop being served. Their event streams end and their catalogs close.

**The operator database holds the registry, nothing else.** Its table `tenants` lists each tenant's:
- short name and host;
- database and role;
- status (`creating`, `active`, `disabled`);
- creation time.

It has migrations of its own (`migrations/operator`).

**One database and one role per tenant.** `imgstow-server tenant create <slug> --host <host>` does the following, with an operator role that has `CREATEDB` and `CREATEROLE`:
1. Creates the role `imgstow_t_<slug>` with a random 256-bit password. It may log in and nothing else: no superuser, no `CREATEDB`, no `CREATEROLE`, no replication, no `BYPASSRLS`.
2. Creates the database `imgstow_t_<slug>`. It is owned by that role, sorts by bytes (ADR 0063), and has `CONNECT` revoked from `PUBLIC`.
3. Builds the schema by connecting as the tenant's role.

If creation fails, the database, the role and the registry row are removed, so a retry starts clean.

The password is kept in `tenants/<slug>/database-password` (0600, folder 0700). It is beside the tenant's data, as S3 credentials are (ADR 0047), and never in the registry. One tenant's role cannot connect to another tenant's database. PostgreSQL itself refuses it, below imgstow.

**The first administrator signs up with a one-time link.** `tenant create` prints `https://<host>/#setup=<token>` once. The operator passes it on through a channel they trust.

The token waits in `tenants/<slug>/setup-token` (0600) and opens only that tenant. Once an account exists the token is spent: setup refuses it, and the file is deleted when the tenant next opens.

The operator commands are `create`, `list`, `disable` and `enable`. None of them reads, changes or signs in to a tenant's data. Disabling keeps the data.

**Cloud defaults:**
- The S3 endpoint policy is public HTTPS endpoints only.
- Listening anywhere but on loopback needs `--trusted-proxy`. A reverse proxy such as Caddy terminates TLS for every tenant host (ADR 0058).
- The operator database address is read only from the environment, from `IMGSTOW_OPERATOR_DATABASE_URL`.

**Media until provided storage.** Until M6 step 5, a tenant's libraries may use only `tenants/<slug>/media` (the folder policy), and its backups go to `tenants/<slug>/backups`. Another tenant's folders are outside every tenant's policy.

## Alternatives considered

- **Shared tables with a `tenant_id` column**, or row-level security. One forgotten filter would leak across tenants, and the owner decided against it.
- **One process per tenant.** This gives the strongest isolation of memory and crashes. But it means process supervision and a port per tenant, and it multiplies the resident memory. It may come later for large tenants. Separate applications in one process keep the data apart in the same way.
- **The operator's role for all tenant databases.** It is simpler, but a bug in one tenant's code path could then reach every database. The tenant role limits that at the database.
- **Passwords in the operator database.** This would put every tenant's key in one table. Files beside each tenant's data keep them apart and match how S3 credentials are kept.

## Consequences

- Isolation is enforced at three levels:
  - by host, in routing;
  - by application, in sessions, share links, events, jobs, caches and credentials;
  - by database role, in PostgreSQL.
- The cross-tenant tests (`apps/server/tests/cloud.rs`):
  - call every protected route with another tenant's ids;
  - try sessions, setup tokens and share links across hosts;
  - connect with one tenant's role to another tenant's database.
- **Residual risks:**
  - The tenant role's password is sent in `CREATE ROLE`. A server that logs DDL statements (`log_statement = ddl` or `all`) would write it to its log, so the handbook says not to do that. Pre-hashing it as SCRAM would need code that imgstow does not write itself.
  - A process-wide fault, such as a panic or memory exhaustion, affects every tenant served by that process.
  - The operator, as the database administrator, can always read the databases outside imgstow. That is the nature of hosting, and the handbook names it.
- Quotas and provided storage per tenant come in M6 step 5.
- The Compose profile, with TLS for many hosts, comes in step 6.
- Deleting a tenant is not offered yet. Disabling keeps the data.

## Correction (2026-12-21, found by the Compose smoke test of ADR 0067)

`REVOKE ALL ON DATABASE … FROM PUBLIC` revoked nothing. The operator is only a member of the tenant's role without `INHERIT`, so it could not act as the database's owner. PostgreSQL warned, and PUBLIC kept `CONNECT`.

A tenant's role could therefore connect to another tenant's database. It could not read anything there: the tables belong to their owner and grant nothing to PUBLIC. The test missed this because the connection succeeded, and only the migrations that followed were refused.

The fix:
- The operator now takes the tenant's role for the `REVOKE`, on a connection that is closed afterwards and never returned to the pool.
- The test opens a bare connection and expects "permission denied for database".

Tenants created before the fix keep PUBLIC's `CONNECT` until it is revoked by hand:
```sql
REVOKE ALL ON DATABASE imgstow_t_<name> FROM PUBLIC
```
Run this as a superuser or as the tenant's role. No such installation is known outside tests.
