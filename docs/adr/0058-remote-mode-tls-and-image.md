# 0058 Remote mode, TLS and the server image

- Status: Accepted
- Date: 2026-12-21
- Requirements: DEP-02 (family server, Docker/OCI images for x86_64 and ARM64, Compose), SEC-01.1 (transport and request guards)
- Builds on: ADR 0006 (loopback and request guards), ADR 0054 (accounts), ADR 0057 (share links)
- Owner decisions (2026-12-21):
  - TLS through a reverse proxy and built in (rustls);
  - Docker images built and tested in CI only, not published.

## Context

Up to now the server refused every address but loopback. A family server must be
reachable from phones and laptops in the house and, through a proxy, from
outside. Then passwords, session cookies and share tokens travel over the
network. The guards against DNS rebinding and cross-site requests (Host and Origin
allow-lists, ADR 0006) must keep working with a real host name.

## Decision

**Remote mode needs accounts and HTTPS.** Any bind address other than loopback
needs both of these, or the server refuses to start:
- the public address people open (`--public-url https://host[:port]`, scheme `https`, no path);
- either built-in TLS (`--tls-cert`, `--tls-key`) or one or more trusted proxies (`--trusted-proxy <ip>`).

The desktop host keeps the access key and loopback; it has no remote mode.
There is no option for plain HTTP to other machines.

**Guards follow the public address.**
- Its host joins the local hosts in the Host allow-list.
- Its origin joins the Origin allow-list. With built-in TLS the local origins become `https://` too.
- Session and share cookies get `Secure`.
- Every response carries `Strict-Transport-Security: max-age=31536000`, without `includeSubDomains`, since the domain may serve other things.

**Built-in TLS** uses rustls with the ring provider, which the S3 client already brings (no AWS-LC, no OpenSSL code).
- Certificates and keys are PEM files, read at start.
- TLS 1.2 and 1.3, with ALPN for HTTP/2 and HTTP/1.1.
- Handshakes run in their own tasks with a 10-second limit, so a slow client holds up no one else.
- rustls marks the ring provider deprecated for lacking post-quantum key exchange. We accept that until the S3 client moves too, so that only one provider is built.

**Trusted proxies** are listed by address.
- Only a request from such an address may name the client, through the last entry of `X-Forwarded-For`; earlier entries come from the client and can be forged.
- From anyone else the header is ignored.
- The limits on failed sign-ins and wrong share tokens count per client.

**The image** (`deploy/docker/Dockerfile`) is built in three stages:
- the web UI with Node;
- the server with the pinned Rust version;
- a Debian trixie slim runtime with `libvips-tools`, `ffmpeg` and `ca-certificates`.

Base images are pinned by digest. The image:
- runs as uid 10001;
- keeps data in the volume `/data`, with `/media` as the media root;
- carries licences under `/usr/share/doc/imgstow`: the AGPL, the inventory, and the licence files of every Rust crate in the binary and of the bundled JavaScript packages.

**Compose** (`deploy/compose`) puts the server behind Caddy, which gets the certificate.
- The two containers share a network with fixed addresses, so the server trusts exactly the proxy.
- The server port is not published.
- The example holds placeholders only.

**CI** builds the image on GitHub's x86_64 and ARM64 runners and runs `deploy/docker/smoke.sh` on both:
- non-root;
- media tools present and found by the server;
- refusal without HTTPS;
- HTTPS with the test-only certificate, no plain HTTP;
- the first administrator with a `Secure` cookie and HSTS.

It checks that the Compose file is valid. Nothing is pushed.

## Alternatives considered

- **QEMU emulation for ARM64** (as first planned): one runner, but building Rust under emulation takes many times longer. GitHub's native ARM64 runners are free for public repositories and test the real architecture.
- **Plain HTTP in the LAN with a warning**: simpler for a home network, but passwords and cookies would cross Wi-Fi in the clear. A reverse proxy with a local certificate or built-in TLS costs little.
- **Trusting `X-Forwarded-For` from everyone, or the first entry**: lets every client choose its own address and get around the sign-in limits.
- **Automatic certificates (ACME) built in**: convenient, but it needs a public port 80 or DNS access and adds much code. Caddy does it well in front of the server.
- **Alpine or distroless runtime**: smaller, but libvips and FFmpeg with their codecs are best kept as the Debian packages people already know.

## Consequences

- Tests:
  - `crates/api/tests/remote.rs` covers public addresses, Secure cookies, HSTS, foreign hosts and origins, and trusted proxies.
  - `apps/server/tests/smoke.rs` covers the refusals and real HTTPS with the test-only certificate in `apps/server/tests/fixtures`.
  - `deploy/docker/smoke.sh` tests the image.
- The image is about 930 MB unpacked (x86_64). Most of it is the libraries of Debian's FFmpeg, which bring Mesa and LLVM through libplacebo. Only a custom FFmpeg build would make it smaller; that is part of the bundling question (license inventory).
- Renewed certificates need a restart of the server; behind Caddy nothing has to be done.
- The licence texts of Debian's FFmpeg build (GPL) apply to the image; FFmpeg runs as a separate program (license inventory).
- Docs: `docs/operations/server.md` covers the modes, the image, Compose, updating and the move from loopback.
