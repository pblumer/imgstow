#!/usr/bin/env bash
# Smoke test of a server image (DEP-02, ADR 0058), run by CI on x86_64 and
# ARM64:  deploy/docker/smoke.sh <image>
# SMOKE_NETWORK=host runs the containers in the host network (for machines
# whose Docker cannot create bridge networks).
# Starts the image with built-in TLS and the test-only certificate, creates
# the first administrator over HTTPS and checks the media tools it reports.
# Then backs up the catalog into a mounted folder, checks the backup and
# restores it into a new volume (ADR 0061).
set -euo pipefail

image=$1
fixtures="$(cd "$(dirname "$0")/../../apps/server/tests/fixtures" && pwd)"
name="imgstow-smoke-$$"
port=18443
base="https://localhost:$port"
work="$(mktemp -d)"
volume="$name-restored"
cleanup() {
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker volume rm -f "$volume" >/dev/null 2>&1 || true
    # Backups belong to the image's user and are private to it.
    if [ -d "$work/backups" ]; then
        docker run --rm "${net[@]}" -v "$work/backups:/backups" --entrypoint sh "$image" \
            -c 'rm -rf /backups/*' >/dev/null 2>&1 || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT
if [ "${SMOKE_NETWORK:-}" = host ]; then
    net=(--network host)
    publish=(-e "IMGSTOW_BIND=127.0.0.1:$port")
else
    net=()
    publish=(-p "127.0.0.1:$port:8787")
fi

echo "--- runs without root"
test "$(docker run --rm "${net[@]}" --entrypoint id "$image" -u)" = 10001

echo "--- media tools are in the image"
docker run --rm "${net[@]}" --entrypoint vipsthumbnail "$image" --version
docker run --rm "${net[@]}" --entrypoint ffmpeg "$image" -hide_banner -version | head -n 1
docker run --rm "${net[@]}" --entrypoint vipsheader "$image" --version
docker run --rm "${net[@]}" --entrypoint ffprobe "$image" -hide_banner -version | head -n 1

echo "--- refuses other machines without an HTTPS address"
if docker run --rm "${net[@]}" "$image" >"$work/refused.log" 2>&1; then
    echo "the server started without an HTTPS address" >&2
    exit 1
fi
grep -q "HTTPS address" "$work/refused.log"

echo "--- serves HTTPS with built-in TLS"
token="$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')"
# The fixtures must be readable by the image's user.
cp "$fixtures"/test-only-cert.pem "$fixtures"/test-only-key.pem "$work/"
chmod 755 "$work"
chmod 644 "$work"/*.pem
# A folder for backups the image's user (uid 10001) can write to.
mkdir "$work/backups"
chmod 777 "$work/backups"
docker run -d --name "$name" "${net[@]}" "${publish[@]}" \
    -v "$work:/tls:ro" \
    -v "$work/backups:/backups" \
    -e IMGSTOW_BACKUP_ROOT=/backups \
    -e IMGSTOW_PUBLIC_URL="$base" \
    -e IMGSTOW_TLS_CERT=/tls/test-only-cert.pem \
    -e IMGSTOW_TLS_KEY=/tls/test-only-key.pem \
    -e IMGSTOW_SETUP_TOKEN="$token" \
    "$image" >/dev/null

curl_tls=(curl --silent --show-error --cacert "$fixtures/test-only-ca.pem")
for _ in $(seq 60); do
    if "${curl_tls[@]}" --fail "$base/api/v1/health" >"$work/health.json" 2>/dev/null; then
        break
    fi
    sleep 1
done
cat "$work/health.json"
echo
grep -q '"status":"ok"' "$work/health.json" || {
    docker logs "$name" >&2
    exit 1
}
if curl --silent --max-time 5 "http://localhost:$port/api/v1/health" | grep -q '"status"'; then
    echo "plain HTTP was served" >&2
    exit 1
fi

echo "--- the first administrator, with a Secure cookie and HSTS"
"${curl_tls[@]}" --fail --dump-header "$work/setup.headers" --output /dev/null \
    -H "Origin: $base" -H 'X-Imgstow-Request: 1' -H 'Content-Type: application/json' \
    --data '{"setup_token":"'"$token"'","username":"smoke","display_name":"Smoke","password":"a long smoke test password"}' \
    "$base/api/v1/setup"
grep -i '^set-cookie:' "$work/setup.headers" | grep -q '; Secure'
grep -qi '^strict-transport-security: max-age=31536000' "$work/setup.headers"
cookie="$(grep -i '^set-cookie:' "$work/setup.headers" | head -n 1 | sed 's/^[^:]*: *//; s/;.*//' | tr -d '\r')"

echo "--- the server finds its media tools"
"${curl_tls[@]}" --fail -H "Cookie: $cookie" "$base/api/v1/system" >"$work/system.json"
for tool in vipsthumbnail ffmpeg; do
    grep -q "\"$tool\"" "$work/system.json" || {
        echo "$tool missing in /api/v1/system" >&2
        cat "$work/system.json" >&2
        exit 1
    }
done
if grep -q '"available":false' "$work/system.json"; then
    echo "a media tool is not available" >&2
    cat "$work/system.json" >&2
    exit 1
fi
echo "--- backs up the catalog, checks and restores the backup"
"${curl_tls[@]}" --fail -H "Cookie: $cookie" -H "Origin: $base" -H 'X-Imgstow-Request: 1' \
    -H 'Content-Type: application/json' --data '{"target":"/backups"}' \
    "$base/api/v1/backups" >"$work/backup.json"
backup="$(sed -n 's/.*"path":"\([^"]*\)".*/\1/p' "$work/backup.json")"
case "$backup" in
/backups/imgstow-backup-*) ;;
*)
    echo "unexpected backup report" >&2
    cat "$work/backup.json" >&2
    exit 1
    ;;
esac
grep -q '"users":1' "$work/backup.json"
docker run --rm "${net[@]}" -v "$work/backups:/backups:ro" "$image" check-backup "$backup" | tee "$work/check.log"
grep -q "is sound" "$work/check.log"
docker run --rm "${net[@]}" -v "$work/backups:/backups:ro" -v "$volume:/data" "$image" \
    restore "$backup" --data-dir /data | tee "$work/restore.log"
grep -q "every row count matches" "$work/restore.log"
if docker run --rm "${net[@]}" -v "$work/backups:/backups:ro" -v "$volume:/data" "$image" \
    restore "$backup" --data-dir /data >"$work/again.log" 2>&1; then
    echo "a restore wrote over a catalog" >&2
    exit 1
fi
grep -q "already holds a catalog" "$work/again.log"
echo "smoke test passed"
