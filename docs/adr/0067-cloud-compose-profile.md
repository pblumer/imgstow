# 0067 The cloud Compose profile

- Status: Accepted
- Date: 2026-12-21
- Requirements: DEP-04 (cloud profile), SEC-01.1 (TLS), IAM-01.6 (tenant scoping)
- Builds on: ADR 0058 (image and Compose), ADR 0063 (PostgreSQL), ADR 0064 (tenants), ADR 0065 (provided storage), ADR 0066 (quotas)

## Context

M6 asks for a cloud profile that runs with test tenants locally or in a test environment. It must have auth and TLS configured, and it must not deploy anything for real or cost anything. The owner chose a Compose profile as the template, with the repository's S3 test server as the provided storage.

A cloud host serves one host name per tenant, and new tenants arrive while it runs. A certificate is needed for every host. Nobody should have to edit the proxy's configuration for each tenant. A stranger must not be able to make the proxy request certificates for arbitrary names.

## Decision

**`deploy/cloud`** has four services on a private network with fixed addresses:

| Service | Role |
| --- | --- |
| `imgstow` | The server image, run as `imgstow-server cloud` |
| `postgres` | `postgres:17-alpine`, pinned by digest. An init script creates the operator role (`CREATEDB`, `CREATEROLE`, no superuser) and its database. |
| `s3` | The S3 test server, built from target `s3-test` of the same Dockerfile and never published |
| `caddy` | The only published port |

Passwords come from `.env` and have no defaults: Compose refuses to start without them. Only Caddy publishes a port, by default `127.0.0.1:8443`. The server image now carries `postgresql-client` (17), so `pg_dump` and `pg_restore` match the database.

**Certificates on demand, asked first.** Caddy serves `https://` for any host with `on_demand` TLS. Before it gets a certificate, it asks the cloud host at `IMGSTOW_TLS_ASK_BIND` (`GET /tls-ask?domain=…`). That listener is separate from the tenants' listener and is not routed through Caddy. It answers 200 only for the host of an active tenant, and only from the registry as last read. A name tried by a stranger costs no database query and gets no certificate.

`IMGSTOW_TLS` chooses the issuer:
- `internal`: Caddy's local authority, for the test environment;
- `acme`: Let's Encrypt, for hosts that public DNS points at the machine.

**The S3 test server gains a serve mode** (`s3-test-server serve`). It listens on a fixed address and keeps its buckets in a volume. It reads its keys from a file, one line `<access> <secret> <prefix>` each. Every key reaches only its prefix. The file is read again when it changes, so new tenants need no restart. No key reaches everything: the buckets are created at start with a key of the process that is dropped at the first reading.

**`tenant.sh`** creates a tenant, writes its key into the S3 server through standard input, gives it its prefix and optionally a storage quota.

**`smoke.sh`** runs in CI on x86_64 and ARM64. It starts the profile with random passwords and creates two tenants. Over HTTPS through Caddy it checks the following:
- a host without a tenant gets no certificate;
- setup links, Secure cookies and HSTS work;
- sessions and ids do not cross tenants;
- a tenant's database role cannot connect to the other database;
- an upload lands below the tenant's prefix only;
- quotas are shown;
- a tenant's `pg_dump` backup passes `check-backup`.

## Alternatives considered

- **A wildcard certificate (DNS challenge).** Caddy would need a DNS provider plugin, which means a custom Caddy build and DNS credentials. On-demand TLS needs neither. An operator may still put a wildcard certificate in front.
- **The question on the tenants' listener.** Requests through Caddy come from Caddy's address, so the answer would be reachable from outside. A separate listener keeps it inside the network.
- **MinIO or another S3 server image.** The owner chose the repository's S3 test server: no download, the same prefix rules as the tests.
- **The S3 test server inside the server image.** Test code would ship with every release.

## Consequences

- The profile is a test environment. Real hosting also needs DNS and backups of the volumes outside the machine, and it needs an owner's decision (specification: no real cloud launch without consent).
- Keys of the S3 test server are files on a volume. A real provider manages its keys and access policies itself (ADR 0065).
- `docs/operations/cloud.md` is the operator handbook. It covers tenants, quotas, backups, updates, secrets and limits.
