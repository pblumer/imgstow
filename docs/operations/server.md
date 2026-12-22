# Running the imgstow server

This guide covers the headless server (`imgstow-server`) in a family or home
network: how other machines reach it, how to run it with Docker Compose, and
how to update it. Decisions: ADR 0054 (accounts) and ADR 0058 (remote mode,
TLS, image). Backups of the catalog and restoring them are described in
[backup.md](backup.md) (ADR 0061).

## How the server can be reached

| Mode | Options | Who can connect |
| --- | --- | --- |
| This machine only (default) | `--bind 127.0.0.1:8787` | browsers on the same machine, over `http://127.0.0.1:8787` |
| Built-in TLS | `--bind 0.0.0.0:8443 --public-url https://photos.example --tls-cert cert.pem --tls-key key.pem` | anyone who can reach the port, over HTTPS |
| Behind a reverse proxy | `--bind 0.0.0.0:8787 --public-url https://photos.example --trusted-proxy 172.30.87.2` | anyone who can reach the proxy; the proxy serves HTTPS |

Each option has an environment variable: `IMGSTOW_BIND`, `IMGSTOW_PUBLIC_URL`,
`IMGSTOW_TLS_CERT`, `IMGSTOW_TLS_KEY` and `IMGSTOW_TRUSTED_PROXIES`
(comma-separated).

- **Every address other than loopback** needs `--public-url` and either built-in TLS or `--trusted-proxy`. The server refuses to start otherwise. It never serves the web UI to other machines over plain HTTP.
- **The public address** is `https://` with a host name and an optional port, nothing else. The server accepts only requests for this host (and its local addresses), and state-changing requests only from its origin. Cookies are `Secure`, and responses carry `Strict-Transport-Security`.
- **Built-in TLS** uses rustls with a PEM certificate chain and its PEM private key (PKCS#8, PKCS#1 or SEC1), for example from Let's Encrypt via certbot or acme.sh. It offers TLS 1.2 and 1.3 with HTTP/2. The certificate is read at start, so restart the server after renewing it.
- **Behind a proxy**, `--trusted-proxy` names the proxy's address.
  - Only requests from that address may name the client in `X-Forwarded-For`; the server takes the last address the proxy added. This keeps the limits on failed sign-ins per client instead of per proxy.
  - The proxy must pass the `Host` header on unchanged (Caddy, nginx with `proxy_set_header Host $host`, Traefik do).
  - Do not publish the server's own port: whoever reaches it directly bypasses HTTPS.
- **The first administrator**: on the first start the server prints a setup link with a one-time token. In Compose it is in `docker compose logs imgstow`. Alternatively set `IMGSTOW_SETUP_TOKEN`. The link uses the public address.

### Floods of requests

imgstow slows down repeated wrong passwords, setup tokens, access keys and share links.

In remote mode it also limits requests per client address (ADR 0071):
- By default 3000 a minute, and 1000 at once after a quiet while. Then the client gets `429` with `Retry-After` until its bucket refills.
- `--request-limit <per minute>` (`IMGSTOW_REQUEST_LIMIT`) changes it, for the server and for `cloud`. `0` turns it off, for a proxy that limits requests itself.
- Behind a trusted proxy each client counts by the address the proxy names. An IPv6 client counts per /64 network. Clients on the same machine are not limited.
- People behind one router share one address and one limit. Raise it if many of them use the server at once.

This stops one machine from keeping the server busy. It does not stop a flood from many addresses: a server reachable from the internet still belongs behind a reverse proxy, and the network in front of it handles such floods. The cloud profile's request quotas protect the provided storage, not the server itself.

## Opening a server in the desktop app

In the desktop app, settings, "Servers": add the server with a name and its
address (`https://photos.example`). The app checks that it answers, is
imgstow, offers a compatible API and has a certificate this computer trusts,
then opens it in a window of its own. People sign in there with their
account. A self-signed certificate is refused: use Let's Encrypt (Caddy
does it) or install your own authority in the system. Nothing passes between
the server window and the libraries on the computer (ADR 0059).

## Docker image

The image is built from this repository. From the first beta on, a tag also publishes it as `ghcr.io/pblumer/imgstow-server:<version>` for x86_64 and ARM64, with no `latest` (ADR 0069). Until then, build it yourself:

```sh
docker build -f deploy/docker/Dockerfile -t imgstow-server:local .
```

- **Contents**: Debian trixie (slim) with `libvips-tools`, `ffmpeg` and `ca-certificates`, plus the server binary with the web UI embedded. That is about 930 MB, mostly FFmpeg's libraries.
- **User**: runs as user `imgstow` (uid 10001), not as root.
- **Data**: in `/data` (a volume). Media in `/media` (`--media-root /media` is the default command).
- **Platforms**: x86_64 and ARM64. CI builds and smoke-tests both (`deploy/docker/smoke.sh`).
- **Licences**: in `/usr/share/doc/imgstow`. That folder holds the AGPL licence of imgstow, the licence inventory, and the licence texts of every Rust crate and bundled JavaScript package. The Debian packages keep theirs in `/usr/share/doc/<package>/copyright`.
  - The FFmpeg of Debian is built with GPL components. It runs as a separate program and is not linked into imgstow.
  - Whoever passes the image on also passes on the obligations of these licences, including the source code offer of the AGPL (the image label `org.opencontainers.image.source` names the repository).

## Docker Compose with Caddy

`deploy/compose` holds an example: the server and Caddy, which gets a
certificate for your domain from Let's Encrypt and renews it.

1. Point a domain at the machine and open ports 80 and 443 to it.
2. Copy `deploy/compose` (keep the repository next to it for the build, or change `build.context`).
3. Copy `example.env` to `.env` and set `IMGSTOW_DOMAIN` (the domain, without `https://`) and `IMGSTOW_MEDIA` (the folder with your media).
4. Run `docker compose up -d --build`, then `docker compose logs imgstow` for the setup link.

The two containers use a network of their own with fixed addresses, so the
server can trust exactly the proxy. Choose another subnet if `172.30.87.0/24`
is already used. Catalog and thumbnails are in the volume `imgstow-data`,
and Caddy's certificates in `caddy-data`.

## The catalog in PostgreSQL

By default the catalog is a SQLite file in the data directory. With `IMGSTOW_DATABASE_URL` the server keeps it in a PostgreSQL database instead (ADR 0063):

```sh
export IMGSTOW_DATABASE_URL='postgres://imgstow:…@db.example:5432/photos?sslmode=verify-full'
imgstow-server create-database      # once: an empty database sorted by bytes (LC_COLLATE 'C')
imgstow-server --data-dir /var/lib/imgstow --media-root /srv/photos
```

What this needs and how it behaves:
- PostgreSQL 16 or newer with the extensions `pg_trgm` and `unaccent`.
- The address is read only from the environment, never from the command line, where other users of the machine could read it. It is never logged.
- `create-database` needs a role that may create databases. Alternatively, an administrator creates the database with `TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'`. The server refuses a database sorted otherwise.
- The data directory is still needed for the thumbnail cache, uploads and the S3 credentials.
- One server at a time uses a database. A second one is refused while the first runs.
- Backups need `pg_dump` and `pg_restore`, see [backup.md](backup.md).

## Many households: the cloud profile

`imgstow-server cloud` serves several tenants from one installation, each at a host name of its own (ADR 0064). Each tenant gets:
- its own PostgreSQL database and role;
- its own accounts;
- its own folder below the data directory.

No tenant can see another, and the operator has no way into a tenant's data through imgstow.

A complete local test environment, made of the server, PostgreSQL, S3 test storage and Caddy, is in `deploy/cloud`. The operator handbook is [cloud.md](cloud.md).

Prepare once:
- A PostgreSQL 16 server or newer, with `pg_trgm` and `unaccent`.
- An operator role with `CREATEDB` and `CREATEROLE`, but not a superuser.
- An operator database owned by that role.
- Statement logging of DDL must stay off (`log_statement` at `none` or `mod`, not `ddl` or `all`): creating a tenant sends its role's password in `CREATE ROLE`.

```sh
export IMGSTOW_OPERATOR_DATABASE_URL='postgres://imgstow_operator:…@db.example/imgstow_operator?sslmode=verify-full'
export IMGSTOW_DATA_DIR=/var/lib/imgstow-cloud

# A tenant: its database and role, its folder, and a one-time setup link.
imgstow-server tenant create familie-muster --host familie-muster.photos.example
imgstow-server tenant list
imgstow-server tenant disable familie-muster   # not served within 15 s; data kept
imgstow-server tenant enable familie-muster
# Only if `tenant create` was interrupted (status `creating`): remove what it left.
imgstow-server tenant discard familie-muster

# Serve every active tenant behind the reverse proxy that terminates TLS;
# the proxy asks at --tls-ask before it gets a certificate (ADR 0067):
imgstow-server cloud --bind 0.0.0.0:8787 --trusted-proxy 10.0.0.2 --tls-ask 10.0.0.3:8788
```

Points to know:
- **Setup link.** `tenant create` prints it once. Pass it to the household's first administrator through a channel you trust. Whoever opens it first creates the administrator, and the link opens only that tenant.
- **Routing.** Point the tenant's host name at the reverse proxy. The proxy passes the `Host` header on unchanged. A host without an active tenant gets 421 "no imgstow at this address", whatever the reason.
- **Tenant folder.** Everything of a tenant lives in `tenants/<slug>/`. Back it up together with the tenant's database. It holds:
  - `data` (cache, uploads, S3 credentials);
  - `media` (the only folder its libraries may use until provided storage);
  - `backups`;
  - `database-password` (0600).
- **S3 endpoints.** A tenant's own buckets must be on public HTTPS endpoints. Your provided storage is the exception, see below.
- **Database access.** As the database administrator you can read every tenant's database outside imgstow. Treat that access as the households' trust in you.
- **Quotas.** They limit a tenant's provided storage (ADR 0066) and apply within 15 s. `none` removes a limit.
  ```sh
  imgstow-server tenant quota familie-muster --storage-mb 50000 --requests-per-day 200000
  ```
  Tenants see their usage in the settings. When a limit is reached, uploads and imports are refused with a plain message, and nothing is deleted.
- **Not yet available.** Deleting a tenant.

### Provided storage

You can give each tenant storage in a bucket of yours (ADR 0065). Create a key for the tenant at your provider and limit it to the tenant's prefix:
- objects only below `tenants/<slug>/` (read, write, delete);
- listing only with a prefix below `tenants/<slug>/`;
- no listing of buckets.

With AWS this is an IAM policy on `arn:aws:s3:::<bucket>/tenants/<slug>/*`, plus `s3:ListBucket` with the condition `s3:prefix` like `tenants/<slug>/*`. Then:

```sh
export IMGSTOW_TENANT_S3_ACCESS_KEY_ID=…  IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY=…
imgstow-server tenant storage familie-muster --endpoint https://s3.example.ch \
  --bucket imgstow-provided --prefix tenants/familie-muster
imgstow-server tenant disable familie-muster && imgstow-server tenant enable familie-muster
```

The tenant's administrators then find "Use the storage of this service" in the S3 dialog. Each library gets its own prefix below the tenant's, and the key is never shown to them.

Your endpoint may be in your private network, because tenants never reach other endpoints there. Never give two tenants the same key: the key is what keeps one tenant's media out of another's reach.

## Updating

1. Read the release notes. The catalog is migrated forward at the first start of a new version. An older version refuses a catalog that a newer one migrated ("migration … was previously applied but is missing"), so going back needs the copy from step 2.
2. Make a backup (Settings → Backup, see [backup.md](backup.md)). To be able to go back to the old version without a restore, also stop the server and copy the data directory (or the `imgstow-data` volume), for example `docker run --rm -v imgstow_imgstow-data:/data -v "$PWD":/backup debian:trixie-slim tar -C /data -czf /backup/imgstow-data.tgz .`.
3. Update the repository, rebuild and start: `git pull && docker compose up -d --build`.
4. Check `docker compose logs imgstow` and the health address `https://<domain>/api/v1/health`, which shows the version.

Media files, XMP sidecars and managed libraries in `/media` are not changed by
an update.

## Moving from loopback to remote mode

A server that ran on loopback keeps its catalog and accounts. Start it with
the remote options above; people sign in once more on the new address,
because browsers keep cookies per host.
