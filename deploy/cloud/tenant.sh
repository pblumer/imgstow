#!/usr/bin/env bash
# Creates a tenant of the local cloud test environment with provided storage
# (ADR 0064, 0065):  ./tenant.sh <name> <host[:port]> [storage MB]
# - creates its database, role and folder, and prints its one-time setup link;
# - writes a key that reaches only tenants/<name>/ into the S3 test server;
# - gives the tenant that prefix of the bucket `provided`, with a quota of
#   storage MB if given.
# Run it next to compose.yaml while the profile is up.
set -euo pipefail
cd "$(dirname "$0")"
if [ $# -lt 2 ]; then
    echo "usage: $0 <name> <host[:port]> [storage MB]" >&2
    exit 2
fi
name=$1
host=$2
compose=(docker compose)

"${compose[@]}" exec -T imgstow imgstow-server tenant create "$name" --host "$host"

random() { head -c "$1" /dev/urandom | od -An -tx1 | tr -d ' \n'; }
IMGSTOW_TENANT_S3_ACCESS_KEY_ID="tenant-$name-$(random 6)"
IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY="$(random 24)"
export IMGSTOW_TENANT_S3_ACCESS_KEY_ID IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY
# The key goes through standard input, never on a command line.
printf '%s %s tenants/%s\n' "$IMGSTOW_TENANT_S3_ACCESS_KEY_ID" "$IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY" "$name" |
    "${compose[@]}" exec -T s3 sh -c 'umask 077 && cat >> /keys/keys'
"${compose[@]}" exec -T -e IMGSTOW_TENANT_S3_ACCESS_KEY_ID -e IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY \
    imgstow imgstow-server tenant storage "$name" \
    --endpoint http://s3:9000 --bucket provided --prefix "tenants/$name"
if [ $# -ge 3 ]; then
    "${compose[@]}" exec -T imgstow imgstow-server tenant quota "$name" --storage-mb "$3"
fi
