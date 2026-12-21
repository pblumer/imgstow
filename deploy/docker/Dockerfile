# syntax=docker/dockerfile:1
# imgstow server image (DEP-02, ADR 0058): Linux x86_64 and ARM64.
#
#   docker build -f deploy/docker/Dockerfile -t imgstow-server .
#
# Base images are pinned by digest (tag in the comment); update them deliberately.

# --- Web UI ---------------------------------------------------------------
# node:24-trixie-slim
FROM node@sha256:fc3d17e5f2086c620cceb5410af6a7b1e44e6e3079865fbd991101784c896fe6 AS web
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY apps/web/ ./
RUN npm run build \
 && mkdir -p /notices/web \
 && for pkg in svelte clsx esm-env; do \
      mkdir -p "/notices/web/$pkg" \
      && find "node_modules/$pkg" -maxdepth 1 -type f -iname 'licen[cs]e*' -exec cp {} "/notices/web/$pkg/" \; ; \
    done

# --- Server ---------------------------------------------------------------
# rust:1.100.1-slim-trixie (the version of rust-toolchain.toml)
FROM rust@sha256:bdf548b9314415469f081d13981d641e7720fb716ca288af2006993cdf8fd819 AS server
WORKDIR /src
COPY . .
COPY --from=web /src/apps/web/dist apps/web/dist
RUN cargo build --release --locked -p imgstow-server \
 && cp target/release/imgstow-server /imgstow-server
# Licence texts of the crates in the server (MIT, BSD and Apache notices
# travel with the binary). crates.txt lists each crate with its licence,
# also for crates that ship no licence file.
RUN mkdir -p /notices/rust \
 && cargo tree --locked -p imgstow-server -e normal --prefix none -f '{p}|{l}' \
    | sed 's/ (\*)$//; s/ (proc-macro)//' | grep -v '(/src' | sort -u > /notices/rust/crates.txt \
 && while IFS='|' read -r package license; do \
      name="${package% v*}"; version="${package##* v}"; \
      dir=$(ls -d "$CARGO_HOME"/registry/src/*/"$name-$version" | head -n 1); \
      mkdir -p "/notices/rust/$name-$version"; \
      find "$dir" -maxdepth 1 -type f \( -iname 'LICEN[CS]E*' -o -iname 'COPYING*' -o -iname 'NOTICE*' -o -iname 'COPYRIGHT*' \) \
        -exec cp {} "/notices/rust/$name-$version/" \; ; \
    done < /notices/rust/crates.txt

# --- Runtime --------------------------------------------------------------
# debian:trixie-slim
FROM debian@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
# Media tools (libvips, FFmpeg) and CA certificates for S3 storage. Their
# licences are in /usr/share/doc/<package>/copyright.
RUN apt-get update \
 && apt-get install -y --no-install-recommends libvips-tools ffmpeg ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && groupadd --system --gid 10001 imgstow \
 && useradd --system --uid 10001 --gid imgstow --home-dir /data --shell /usr/sbin/nologin imgstow \
 && mkdir -p /data /media /backups \
 && chown imgstow:imgstow /data /backups \
 && chmod 700 /data
COPY --from=server /imgstow-server /usr/local/bin/imgstow-server
COPY LICENSE /usr/share/doc/imgstow/LICENSE
COPY docs/legal/license-inventory.md /usr/share/doc/imgstow/license-inventory.md
COPY --from=web /notices/web /usr/share/doc/imgstow/third-party/web
COPY --from=server /notices/rust /usr/share/doc/imgstow/third-party/rust

LABEL org.opencontainers.image.title="imgstow server" \
      org.opencontainers.image.description="Self-hosted photo and video library" \
      org.opencontainers.image.licenses="AGPL-3.0-only" \
      org.opencontainers.image.source="https://github.com/pblumer/imgstow"

USER imgstow:imgstow
ENV IMGSTOW_DATA_DIR=/data \
    IMGSTOW_BIND=0.0.0.0:8787
VOLUME ["/data"]
EXPOSE 8787
ENTRYPOINT ["/usr/local/bin/imgstow-server"]
CMD ["--media-root", "/media"]
