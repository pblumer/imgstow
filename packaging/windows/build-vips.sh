#!/usr/bin/env bash
# Cross-compiles libvips for Windows x86_64 in a container (ADR 0073):
#   packaging/windows/build-vips.sh <output folder>
# The recipes are those of libvips/build-win64-mxe at a pinned commit, in the
# "web" variant (no GPL component, no HEVC), plus LibRaw for camera RAW.
# Everything is linked as separate DLLs, so that each LGPL library can be
# replaced.
set -euo pipefail

commit=44e457a602120e178a501b4099c44ad40820a09e # v8.19.0
base=ghcr.io/libvips/build-win64-mxe@sha256:970388939ec2c372f2b6be17bcf630b8228b24107264b978c08ff9c1e416b032

out=$(realpath -m "${1:?usage: build-vips.sh <output folder>}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

git -C "$work" init -q
git -C "$work" fetch -q --depth 1 https://github.com/libvips/build-win64-mxe "$commit"
git -C "$work" checkout -q FETCH_HEAD
cd "$work"

# The compilers come from the pinned image instead of "latest".
sed -i "s#^image=\"ghcr.io/libvips/build-win64-mxe:latest\"#image=\"$base\"#" build.sh
grep -qF "image=\"$base\"" build.sh

# PPM, which imgstow uses between the steps of an edit, and LibRaw, which the project builds only for its "all" variant (that one has
# GPL components).
web=build/plugins/web-deps
sed -i '/-Draw=disabled/d; /-Dppm=false/d' $web/overrides.mk
sed -i 's/^\$(PKG)_DEPS     := \$(vips_DEPS)$/& libraw/' $web/vips-web.mk
sed -i '/"proxy-libintl"/a\     printf '"'"'  "raw": "$(libraw_VERSION)",\\n'"'"'; \\' $web/vips-web.mk
if grep -qE 'raw=disabled|ppm=false' $web/overrides.mk; then exit 1; fi
grep -q '(vips_DEPS) libraw$' $web/vips-web.mk
grep -q '"raw"' $web/vips-web.mk

sed -i 's/run --rm -t /run --rm /' build.sh # no terminal in CI
# The download cache needs BuildKit; without it any Docker can build.
sed -i 's/^RUN --mount=type=cache,[^ ]* \\$/RUN \\/' container/Dockerfile
if grep -q -- '--mount' container/Dockerfile; then exit 1; fi
./build.sh --target x86_64-w64-mingw32.shared vips-web
cp packaging/vips-dev-x64-web-*.zip "$out/"
ls -l "$out"
