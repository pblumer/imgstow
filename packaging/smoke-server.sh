#!/usr/bin/env bash
# Smoke test of the headless server (ADR 0069):
#   packaging/smoke-server.sh <imgstow-server binary or .tar.gz> <version>
# Starts it on loopback with empty folders and checks its health, its
# version and that it serves the web interface.
set -euo pipefail
what=$1 version=$2
work=$(mktemp -d)
if [[ $what == *.tar.gz ]]; then
  tar -C "$work" -xzf "$what"
  bin=$(ls "$work"/*/imgstow-server)
else
  bin=$what
fi
mkdir -p "$work/data" "$work/media"
port=$((20000 + RANDOM % 20000))
"$bin" --data-dir "$work/data" --media-root "$work/media" --bind "127.0.0.1:$port" > "$work/server.log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true; rm -rf "$work"' EXIT
for _ in $(seq 1 60); do
  curl -fsS "http://127.0.0.1:$port/api/v1/health" > "$work/health.json" 2>/dev/null && break
  kill -0 $pid 2>/dev/null || { cat "$work/server.log"; echo "the server stopped"; exit 1; }
  sleep 0.5
done
cat "$work/health.json"; echo
grep -q "\"version\":\"$version\"" "$work/health.json" || { echo "expected version $version"; exit 1; }
curl -fsS "http://127.0.0.1:$port/" | grep -qi "<!doctype html" || { echo "no web interface"; exit 1; }
grep -E "media tool" "$work/server.log" || true
echo "smoke test passed: imgstow-server $version"
