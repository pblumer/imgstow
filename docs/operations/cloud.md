# Operating the cloud profile

This handbook is for operators of the cloud profile: many households served from one installation (ADR 0064 to 0067). It starts with the local test environment in `deploy/cloud`. The same steps apply to a real installation, which needs your own decision, DNS, a real S3 provider and backups off the machine. Nothing here sets up real hosting, buys resources or publishes images.

The commands themselves are described in [server.md](server.md#many-households-the-cloud-profile).

## The test environment

`deploy/cloud` runs four services on a private network:

| Service | What it is | Reachable from |
| --- | --- | --- |
| `caddy` | HTTPS for every tenant host, certificates on demand | your machine, `127.0.0.1:8443` |
| `imgstow` | `imgstow-server cloud`, a folder per tenant in the `imgstow-data` volume | Caddy only |
| `postgres` | PostgreSQL 17: the operator database and one database per tenant | the server only |
| `s3` | The repository's S3 test server as provided storage, bucket `provided` | the server only |

Start it:

```sh
cd deploy/cloud
cp example.env .env           # set both passwords to long random values
docker compose up -d --build
./tenant.sh anna anna.cloud.localhost:8443        # prints anna's setup link
./tenant.sh ben  ben.cloud.localhost:8443 5000    # with a 5 GB storage quota
docker compose restart imgstow                     # tenants open with their storage
```

Names under `.localhost` reach your own machine. The certificates come from Caddy's local authority. To trust it in a browser or in curl, copy it out:

```sh
docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt ./caddy-root.crt
curl --cacert caddy-root.crt https://anna.cloud.localhost:8443/api/v1/health
```

Open the setup link in a browser that trusts `caddy-root.crt`. The household's first administrator creates their account there. `deploy/cloud/smoke.sh` does all of this with two tenants and checks that they stay apart. CI runs it on every change.

## Tenants

| Task | Command (`docker compose exec imgstow imgstow-server …`) |
| --- | --- |
| Create, print the setup link | `tenant create <name> --host <host>` |
| List with status and quotas | `tenant list` |
| Stop serving (data kept) | `tenant disable <name>` |
| Serve again | `tenant enable <name>` |
| Clean up an interrupted creation | `tenant discard <name>` (only while `creating`) |
| Quotas | `tenant quota <name> --storage-mb N --requests-per-day N` (`none`: unlimited) |
| Provided storage | `tenant storage <name> --endpoint … --bucket … --prefix …` (key from the environment) |

Things to keep in mind:
- **Setup links.** A setup link is shown once. Pass it on through a channel you trust: whoever opens it first becomes the household's administrator.
- **Applying changes.** Changes to status and quotas apply within 15 seconds. New provided storage applies when the tenant next opens: disable and enable the tenant, or restart the server.
- **Certificates.** Caddy gets a certificate for a host only after the server has confirmed that the host belongs to an active tenant. A disabled tenant's host gets no new certificate. One that Caddy already holds is answered with 421.
- **Unfinished tenants.** A tenant is served only once `tenant create` has finished every step. If a step fails, everything already made is removed again. After a crash the tenant stays `creating` and is never served; `tenant discard` removes its database, role, entry and folder, so the name can be used again.
- **Deleting a tenant.** This is not available yet. Disable the tenant instead.

## Provided storage and its keys

`tenant.sh` creates a key for each tenant and writes it into the S3 test server's key file (volume `s3-keys`). That key reaches only `tenants/<name>/`. It then passes the key to `tenant storage` through the environment, never on a command line.

With a real provider, create the key and its access policy there, as [server.md](server.md#provided-storage) describes. Never give two tenants the same key.

## Quotas

Quotas limit what a tenant keeps in the provided storage and how many requests it sends there per day (ADR 0066):
- **Measuring.** Stored bytes are measured at the provider when the tenant opens and every hour after that.
- **Visibility.** Tenants see their usage under Settings → Storage of this service.
- **At the limit.** Uploads and imports are refused (HTTP 507), and nothing is deleted.
- **Not limited.** A tenant's own buckets are not limited by these quotas.

## Backups

Each tenant's data lives in three places:

| What | Where | How to back it up |
| --- | --- | --- |
| Catalog | the tenant's database `imgstow_t_<name>` | The tenant's administrators make backups in the app (`pg_dump`, written below `tenants/<name>/backups`). As operator: `pg_dump --format=custom` per database. |
| Files | `tenants/<name>/` in `imgstow-data` | Copy the volume: it holds settings, cache, credentials and the backups. |
| Media | the provided bucket below `tenants/<name>/` | At the provider (versioning, replication). In the test environment: volume `s3-data`. |

Also back up:
- the operator database `imgstow_operator` (the registry and quotas);
- the volume `s3-keys` (test environment only).

Keep copies on another machine. To restore one tenant, follow [backup.md](backup.md#a-catalog-in-postgresql): create an empty database for its role and run `imgstow-server restore`.

## Updates

1. Read the release notes. Each tenant's catalog is migrated forward when it opens.
2. Back up the operator database, every tenant database and the volumes. Going back to an older version needs these copies.
3. Update the repository, then run `docker compose up -d --build`.
4. Check `docker compose logs imgstow`. Then open `https://<tenant host>/api/v1/health` for a few tenants: the answer shows the version.

## Secrets

| Secret | Where it lives | Who needs it |
| --- | --- | --- |
| PostgreSQL superuser password | `.env` | Only for the first start and for repairs |
| Operator role password | `.env`, the server's environment | The server |
| A tenant's database password | `tenants/<name>/database-password` (0600) | The server, for that tenant |
| A tenant's storage key | `tenants/<name>/provided-storage.json` (0600), and the S3 key file | The server, for that tenant |
| Setup links | printed once, `tenants/<name>/setup-token` until used | The household's first administrator |

Rules for handling them:
- None of these appear in logs, the API or exports.
- Keep `.env` readable by you only.
- Statement logging of DDL must stay off in PostgreSQL: creating a tenant sends its role's password.

## Limits of this profile

- **Admin access.** The database administrator can read every tenant's database, and the volumes hold every tenant's files. Tenants trust the operator with that.
- **Request counts.** The counts behind the request quotas restart with the server. They protect against floods and are not billing records.
- **Shared resources.** CPU and memory are shared. A busy tenant slows the others down.
- **Test-only key handling.** The S3 test server's key file and the local certificate authority are for testing. A real installation uses a real provider, public DNS and `IMGSTOW_TLS=acme`, which needs ports 80 and 443 reachable from the internet. That step needs the owner's decision.
