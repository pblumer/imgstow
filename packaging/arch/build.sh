#!/usr/bin/env bash
# Builds the Arch package from the current commit (ADR 0069):
#   packaging/arch/build.sh [output-dir]
# The source archive holds the committed tree only (git archive), so
# uncommitted changes are not packaged.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
out=$(mkdir -p "${1:-$repo/target/arch}" && cd "${1:-$repo/target/arch}" && pwd)
pkgver=$(node "$repo/scripts/version.mjs" arch)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git -C "$repo" archive --format=tar.gz --prefix="imgstow-$pkgver/" -o "$work/imgstow-$pkgver.tar.gz" HEAD
sed "s/^pkgver=.*/pkgver=$pkgver/" "$repo/packaging/arch/PKGBUILD" > "$work/PKGBUILD"
(cd "$work" && PKGDEST="$out" makepkg --force --cleanbuild --noconfirm ${MAKEPKG_ARGS:-})
ls "$out"
