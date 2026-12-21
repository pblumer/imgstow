#!/usr/bin/env bash
# Smoke test of the cloud Compose profile (DEP-04, ADR 0067), run by CI:
#   deploy/cloud/smoke.sh
# Expects the images IMGSTOW_IMAGE (server) and IMGSTOW_S3_IMAGE (target
# s3-test) to be built. Starts the profile with random passwords, creates two
# tenants with provided storage and checks over HTTPS through Caddy that:
# - certificates are issued for tenant hosts only;
# - each tenant's first administrator signs up with its setup link;
# - sessions, ids and database roles do not reach the other tenant;
# - an upload lands below the tenant's own prefix of the provided bucket;
# - quotas are shown, and a tenant's backup (pg_dump) is sound.
# CLOUD_SMOKE_DIRECT=1 leaves Caddy out and talks to the cloud host directly
# (plain HTTP to its address in the Compose network, Linux only).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
fixtures="$(cd "$here/../../tests/fixtures/media" && pwd)"
work="$(mktemp -d)"
port=18443
direct="${CLOUD_SMOKE_DIRECT:-}"
export COMPOSE_PROJECT_NAME="imgstow-cloud-smoke"
export COMPOSE_FILE="$here/compose.yaml"
export COMPOSE_ENV_FILES="$work/env"
export IMGSTOW_IMAGE="${IMGSTOW_IMAGE:-imgstow-server:local}"
export IMGSTOW_S3_IMAGE="${IMGSTOW_S3_IMAGE:-imgstow-s3-test:local}"
random() { head -c "$1" /dev/urandom | od -An -tx1 | tr -d ' \n'; }
cat >"$work/env" <<EOF
IMGSTOW_POSTGRES_PASSWORD=$(random 24)
IMGSTOW_OPERATOR_PASSWORD=$(random 24)
IMGSTOW_HTTPS_ADDRESS=127.0.0.1
IMGSTOW_HTTPS_PORT=$port
IMGSTOW_TLS=internal
EOF
compose=(docker compose)
cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        "${compose[@]}" logs --no-color --tail 80 >&2 || true
    fi
    "${compose[@]}" down --volumes --remove-orphans >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT

json() { python3 -I -c 'import json,sys; v=json.load(sys.stdin)
for k in sys.argv[1].split("."): v=v[int(k)] if k.isdigit() else v[k]
print(v if not isinstance(v,(dict,list)) else json.dumps(v))' "$1"; }

if [ -n "$direct" ]; then
    services=(imgstow postgres s3)
    domain="cloud.test"
else
    services=()
    domain="cloud.localhost"
fi
anna="anna.$domain:$port"
ben="ben.$domain:$port"

echo "--- starts the profile"
"${compose[@]}" up -d --no-build "${services[@]}"
for _ in $(seq 60); do
    if "${compose[@]}" exec -T imgstow imgstow-server tenant list >/dev/null 2>&1; then
        break
    fi
    sleep 1
done
"${compose[@]}" exec -T imgstow imgstow-server tenant list >/dev/null

echo "--- two tenants with provided storage"
"$here/tenant.sh" anna "$anna" | tee "$work/anna.txt"
"$here/tenant.sh" ben "$ben" 50 | tee "$work/ben.txt"
setup_of() { sed -n 's/.*#setup=\([0-9A-Za-z_-]*\).*/\1/p' "$work/$1.txt" | head -n 1; }
# Provided storage takes effect when the tenant opens; the registry is read
# again every 15 s.
"${compose[@]}" restart imgstow >/dev/null

# call <host> <method> <path> [cookie] [JSON body | @file] -> writes
# $work/reply, prints the status
call() {
    local host=$1 method=$2 path=$3 cookie=${4:-} body=${5:-}
    local args=(--silent --show-error --output "$work/reply" --write-out '%{http_code}'
        --dump-header "$work/headers" -X "$method"
        -H "Origin: https://$host" -H 'X-Imgstow-Request: 1')
    if [ -n "$cookie" ]; then args+=(-H "Cookie: $cookie"); fi
    case "$body" in
    "") ;;
    @*) args+=(-H 'Content-Type: application/octet-stream' --data-binary "$body") ;;
    *) args+=(-H 'Content-Type: application/json' --data "$body") ;;
    esac
    if [ -n "$direct" ]; then
        curl "${args[@]}" -H "Host: $host" "http://172.30.88.3:8787$path"
    else
        curl "${args[@]}" --resolve "${host%:*}:$port:127.0.0.1" --cacert "$work/root.crt" "https://$host$path"
    fi
}
expect() {
    local want=$1 got=$2 what=$3
    if [ "$got" != "$want" ]; then
        echo "$what: expected $want, got $got" >&2
        cat "$work/reply" >&2
        echo >&2
        exit 1
    fi
}

if [ -z "$direct" ]; then
    echo "--- certificates for tenant hosts only"
    # A new tenant is known to the certificate question within 15 s.
    for _ in $(seq 40); do
        if curl --silent --insecure --output /dev/null --resolve "anna.$domain:$port:127.0.0.1" \
            "https://$anna/api/v1/health"; then
            break
        fi
        sleep 1
    done
    "${compose[@]}" cp caddy:/data/caddy/pki/authorities/local/root.crt "$work/root.crt"
    if curl --silent --max-time 10 --output /dev/null --resolve "nobody.$domain:$port:127.0.0.1" \
        --cacert "$work/root.crt" "https://nobody.$domain:$port/api/v1/health"; then
        echo "a certificate was issued for a host without a tenant" >&2
        exit 1
    fi
    for _ in $(seq 40); do
        if [ "$(call "$ben" GET /api/v1/health)" = 200 ]; then break; fi
        sleep 1
    done
else
    for _ in $(seq 40); do
        if [ "$(call "$ben" GET /api/v1/health 2>/dev/null)" = 200 ]; then break; fi
        sleep 1
    done
fi
expect 200 "$(call "$anna" GET /api/v1/health)" "health of anna"
expect 200 "$(call "$ben" GET /api/v1/health)" "health of ben"

echo "--- each tenant's administrator signs up with its setup link"
sign_up() {
    local host=$1 token=$2 name=$3
    expect 201 "$(call "$host" POST /api/v1/setup '' \
        '{"setup_token":"'"$token"'","username":"'"$name"'","display_name":"'"$name"'","password":"a long smoke test password"}')" \
        "setup of $name"
    if [ -z "$direct" ]; then
        grep -i '^set-cookie:' "$work/headers" | grep -q '; Secure'
        grep -qi '^strict-transport-security:' "$work/headers"
    fi
    grep -i '^set-cookie:' "$work/headers" | head -n 1 | sed 's/^[^:]*: *//; s/;.*//' | tr -d '\r'
}
anna_cookie="$(sign_up "$anna" "$(setup_of anna)" anna)"
ben_cookie="$(sign_up "$ben" "$(setup_of ben)" ben)"
status="$(call "$anna" POST /api/v1/setup '' \
    '{"setup_token":"'"$(setup_of ben)"'","username":"x","display_name":"x","password":"a long smoke test password"}')"
case "$status" in
4??) ;;
*) expect 4xx "$status" "ben's setup link at anna" ;;
esac

echo "--- sessions and ids stay with their tenant"
expect 201 "$(call "$anna" POST /api/v1/libraries "$anna_cookie" '{"name":"Family"}')" "library of anna"
library="$(json id <"$work/reply")"
expect 401 "$(call "$ben" GET /api/v1/libraries "$anna_cookie")" "anna's session at ben"
status="$(call "$ben" GET "/api/v1/libraries/$library/assets" "$ben_cookie")"
case "$status" in
403 | 404) ;;
*) expect "403 or 404" "$status" "anna's library at ben" ;;
esac
expect 200 "$(call "$ben" GET /api/v1/libraries "$ben_cookie")" "libraries of ben"
python3 -I -c 'import json,sys; assert json.load(sys.stdin) == [], "ben sees libraries"' <"$work/reply"

echo "--- database roles reach only their own database"
ben_password="$("${compose[@]}" exec -T imgstow cat /data/tenants/ben/database-password)"
if "${compose[@]}" exec -T -e PGPASSWORD="$ben_password" postgres \
    psql -h 127.0.0.1 -U imgstow_t_ben -d imgstow_t_anna -c 'SELECT 1' >"$work/psql.log" 2>&1; then
    echo "ben's role connected to anna's database" >&2
    exit 1
fi
grep -q "permission denied" "$work/psql.log"

echo "--- an upload lands below the tenant's prefix"
expect 201 "$(call "$anna" POST "/api/v1/libraries/$library/provided-storage" "$anna_cookie" '{}')" "provided storage"
root="$(json id <"$work/reply")"
expect 201 "$(call "$anna" POST "/api/v1/libraries/$library/uploads" "$anna_cookie" '{"target_root_id":"'"$root"'"}')" "upload"
upload="$(json id <"$work/reply")"
cp "$fixtures/no-exif.png" "$work/photo.png"
expect 201 "$(call "$anna" PUT "/api/v1/uploads/$upload/files/photo.png" "$anna_cookie" "@$work/photo.png")" \
    "file of the upload"
expect 202 "$(call "$anna" POST "/api/v1/uploads/$upload/import" "$anna_cookie" '{}')" "import of the upload"
import="$(json id <"$work/reply")"
wait_job() {
    for _ in $(seq 60); do
        call "$anna" GET "/api/v1/jobs/$1" "$anna_cookie" >/dev/null
        case "$(json status <"$work/reply")" in
        succeeded) return 0 ;;
        failed | cancelled | completed_with_errors)
            cat "$work/reply" >&2
            return 1
            ;;
        esac
        sleep 1
    done
    return 1
}
wait_job "$(json plan_job_id <"$work/reply")"
expect 202 "$(call "$anna" POST "/api/v1/imports/$import/start" "$anna_cookie")" "start of the import"
wait_job "$(json copy_job_id <"$work/reply")"
"${compose[@]}" exec -T s3 sh -c 'cd /data/provided && find . -type f' >"$work/objects.txt"
grep -q '^./tenants/anna/' "$work/objects.txt" || {
    echo "the upload is not below tenants/anna/" >&2
    cat "$work/objects.txt" >&2
    exit 1
}
if grep -v '^./tenants/anna/' "$work/objects.txt" | grep -q .; then
    echo "objects outside the tenant's prefix:" >&2
    cat "$work/objects.txt" >&2
    exit 1
fi

echo "--- quotas are shown"
expect 200 "$(call "$ben" GET /api/v1/system "$ben_cookie")" "system of ben"
test "$(json provided_quota.storage_bytes_limit <"$work/reply")" = 50000000

echo "--- a tenant's backup is sound"
expect 201 "$(call "$anna" POST /api/v1/backups "$anna_cookie" '{"target":"/data/tenants/anna/backups"}')" "backup of anna"
backup="$(json path <"$work/reply")"
"${compose[@]}" exec -T imgstow imgstow-server check-backup "$backup" | tee "$work/check.log"
grep -q "is sound" "$work/check.log"
echo "cloud smoke test passed"
