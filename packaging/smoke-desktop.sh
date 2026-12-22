#!/usr/bin/env bash
# Smoke test of an installed desktop app (ADR 0069), without a window:
#   packaging/smoke-desktop.sh <executable> <version> tools|none|any
# The app starts its API with an empty data folder and reports its health and
# media tools (`--self-test`). `tools`: every tool must be found (the package
# brings them); `none` or `any`: the tools are reported, found or not.
set -euo pipefail
exe=$1 version=$2 tools=$3
report=$(mktemp -d)/self-test.json
# A Windows program needs a Windows path (Git Bash).
arg=$report
command -v cygpath >/dev/null && arg=$(cygpath -w "$report")
"$exe" --self-test "$arg" || { cat "$report" 2>/dev/null; echo "self-test failed"; exit 1; }
cat "$report"
node - "$report" "$version" "$tools" <<'JS'
const [file, version, tools] = process.argv.slice(2);
const report = JSON.parse(require('node:fs').readFileSync(file, 'utf8'));
const fail = (why) => { console.error(`smoke test: ${why}`); process.exit(1); };
if (report.ok !== true) fail(`the API did not start: ${report.error}`);
if (report.health.status !== 'ok') fail(`health is ${report.health.status}`);
if (report.health.version !== version) fail(`version ${report.health.version}, expected ${version}`);
const missing = report.tools.filter((t) => !t.available).map((t) => t.name);
if (tools === 'tools' && missing.length > 0) fail(`media tools missing: ${missing.join(', ')}`);
if (tools === 'none' && missing.length !== report.tools.length) console.log('note: some media tools were found on this machine');
console.log(`smoke test passed: ${version}, tools ${missing.length ? `missing: ${missing.join(', ')}` : 'all found'}`);
JS
