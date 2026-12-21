#!/usr/bin/env bash
# Runs a command with a throw-away PostgreSQL server (ADR 0063), for the
# catalog tests on PostgreSQL:
#
#   scripts/with-postgres.sh cargo test -p imgstow-catalog
#
# The server lives in a temporary directory, listens only on a Unix socket
# there, trusts the current user and is removed afterwards. It needs the
# PostgreSQL server programs (`initdb`, `pg_ctl`; version 16 or newer) on PATH
# or in `$PG_BIN`.
set -euo pipefail

if [ $# -eq 0 ]; then
  echo "usage: $0 command [args...]" >&2
  exit 2
fi
bin="${PG_BIN:-}"
if [ -z "$bin" ] && ! command -v initdb >/dev/null 2>&1 && command -v pg_config >/dev/null 2>&1; then
  bin="$(pg_config --bindir)"
fi
initdb="${bin:+$bin/}initdb"
pg_ctl="${bin:+$bin/}pg_ctl"
command -v "$initdb" >/dev/null || { echo "initdb not found; install the PostgreSQL server or set PG_BIN" >&2; exit 1; }

dir="$(mktemp -d "${TMPDIR:-/tmp}/imgstow-pg.XXXXXX")"
cleanup() {
  "$pg_ctl" -D "$dir/data" -m immediate stop >/dev/null 2>&1 || true
  rm -rf "$dir"
}
trap cleanup EXIT

"$initdb" -D "$dir/data" -U postgres -A trust --no-sync --locale=C -E UTF8 >"$dir/initdb.log"
"$pg_ctl" -D "$dir/data" -l "$dir/server.log" -w \
  -o "-c listen_addresses='' -k $dir -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c max_connections=200" \
  start >/dev/null

export IMGSTOW_TEST_POSTGRES="postgres://postgres@localhost/postgres?host=$dir"
export IMGSTOW_REQUIRE_POSTGRES=1
"$@"
