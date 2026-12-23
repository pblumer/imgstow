#!/usr/bin/env bash
# Cross-compiles libvips for Windows x86_64 in a container (ADR 0073):
#   packaging/windows/build-vips.sh <output folder>
# Writes vips-windows-x64.zip (programs, DLLs, licences, components.json) and
# vips-windows-x64-sources.tar (the sources it was built from).
# The recipes are those of libvips/build-win64-mxe at a pinned commit, in the
# "web" variant (no GPL component, no HEVC), plus LibRaw for camera RAW.
# Everything is linked as separate DLLs, so that each LGPL library can be
# replaced.
set -euo pipefail

commit=44e457a602120e178a501b4099c44ad40820a09e # v8.19.0
base=ghcr.io/libvips/build-win64-mxe@sha256:970388939ec2c372f2b6be17bcf630b8228b24107264b978c08ff9c1e416b032

out=$(realpath -m "${1:?usage: build-vips.sh <output folder>}")
here=$(dirname "$(realpath "$0")")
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
# Without what imgstow never uses: SVG and text (librsvg, pango and their
# libraries), archives and palette images. Less to ship and to attack. expat,
# which libvips always needs, and libpng came with them.
sed -i 's/^\$(PKG)_DEPS     := \$(vips_DEPS)$/$(PKG)_DEPS     := $(filter-out librsvg pango libarchive libimagequant cgif,$(vips_DEPS)) expat libpng libraw/' $web/vips-web.mk
sed -i 's/^vips_MESON_OPTS = \\$/&\n    -Drsvg=disabled \\\n    -Dpangocairo=disabled \\\n    -Dfontconfig=disabled \\\n    -Darchive=disabled \\\n    -Dimagequant=disabled \\\n    -Dcgif=disabled \\/' $web/overrides.mk
# The packaging copies `etc`, which only fontconfig would have made.
sed -i 's#^cp -Lr $install_dir/{share,etc} $repackage_dir#mkdir -p $install_dir/{share,etc}\n&#' packaging/package-vips.sh
if grep -qE 'raw=disabled|ppm=false' $web/overrides.mk; then exit 1; fi
grep -q 'cgif,$(vips_DEPS)) expat libpng libraw$' $web/vips-web.mk
grep -q 'Dcgif=disabled' $web/overrides.mk
grep -q 'mkdir -p $install_dir' packaging/package-vips.sh

sed -i 's/run --rm -t /run --rm /' build.sh # no terminal in CI
# The download cache needs BuildKit; without it any Docker can build.
sed -i 's/^RUN --mount=type=cache,[^ ]* \\$/RUN \\/' container/Dockerfile
if grep -q -- '--mount' container/Dockerfile; then exit 1; fi
./build.sh --target x86_64-w64-mingw32.shared vips-web

# The programs with their DLLs, the licences and the sources.
runtime=docker
if command -v podman > /dev/null; then runtime=podman; fi
package=$work/vips-windows-x64
mkdir -p "$package" unpacked sources
unzip -q packaging/vips-dev-x64-web-*.zip -d unpacked
cp unpacked/vips-dev-*/bin/{vips,vipsheader,vipsthumbnail}.exe unpacked/vips-dev-*/bin/*.dll "$package/"
container=$($runtime create libvips-build-win-mxe)
$runtime cp "$container:/usr/local/mxe/pkg/." sources/
$runtime rm "$container" > /dev/null
cp -r build container packaging/*.sh build.sh sources/
ls -l "$package" sources
python3 "$here/../collect.py" sources "$package"
rm -f "$out"/vips-windows-x64*
(cd "$work" && zip -qr "$out/vips-windows-x64.zip" vips-windows-x64)
tar -cf "$out/vips-windows-x64-sources.tar" -C sources .
ls -l "$out"
