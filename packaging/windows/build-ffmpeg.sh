#!/usr/bin/env bash
# Cross-compiles FFmpeg for Windows x86_64 on Debian or Ubuntu (ADR 0073):
#   packaging/windows/build-ffmpeg.sh <output folder>
# Writes ffmpeg-windows-x64.zip (programs, DLLs, licences, components.json)
# and ffmpeg-windows-x64-sources.tar (the sources it was built from).
# Needs: gcc-mingw-w64-x86-64-posix g++-mingw-w64-x86-64-posix cmake meson
#        nasm make pkg-config git curl zip
# LGPL only: neither --enable-gpl, --enable-version3 nor --enable-nonfree.
# FFmpeg's libraries are separate DLLs, so that they can be replaced; the
# codec libraries inside (libvpx, Opus, dav1d, SVT-AV1) are BSD-licensed.
# IMGSTOW_HEVC=1 also builds FFmpeg's HEVC decoder (patents, ADR 0073).
set -euo pipefail

ffmpeg=8.1.4  ffmpeg_sha=8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac
libvpx=1.17.0 libvpx_sha=1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a
opus=1.6.1    opus_sha=6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1
dav1d=1.5.5   dav1d_sha=ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e
svtav1=4.3.0  svtav1_commit=e3d63405f9ba8219913a7276c2c47d10e5d022fe

out=$(realpath -m "${1:?usage: build-ffmpeg.sh <output folder>}")
here=$(dirname "$(realpath "$0")")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
host=x86_64-w64-mingw32
prefix=$work/prefix
jobs=$(nproc)
mkdir -p "$out" "$prefix"
cd "$work"

fetch() { # <file> <sha256> <url>
  curl -fsSL --retry 3 -o "$1" "$3"
  echo "$2  $1" | sha256sum -c -
  tar -xf "$1"
}
fetch ffmpeg.tar.xz "$ffmpeg_sha" "https://ffmpeg.org/releases/ffmpeg-$ffmpeg.tar.xz"
fetch libvpx.tar.gz "$libvpx_sha" "https://github.com/webmproject/libvpx/archive/refs/tags/v$libvpx.tar.gz"
fetch opus.tar.gz "$opus_sha" "https://downloads.xiph.org/releases/opus/opus-$opus.tar.gz"
fetch dav1d.tar.xz "$dav1d_sha" "https://downloads.videolan.org/pub/videolan/dav1d/$dav1d/dav1d-$dav1d.tar.xz"
git init -q svt-av1
git -C svt-av1 fetch -q --depth 1 https://gitlab.com/AOMediaCodec/SVT-AV1.git "$svtav1_commit"
git -C svt-av1 checkout -q FETCH_HEAD

export CC=$host-gcc-posix CXX=$host-g++-posix AR=$host-ar STRIP=$host-strip
export PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig
# The compiler's runtime goes into the DLLs (GCC runtime library exception).
# The linker takes the first folder that has a library in any form: with only
# the static winpthreads in ours, no libwinpthread-1.dll is needed.
static=(-static-libgcc -static-libstdc++)
mkdir -p "$prefix/lib"
for lib in libpthread.a libwinpthread.a; do
  cp "$($CC -print-file-name=$lib)" "$prefix/lib/"
done

(mkdir vpx-build && cd vpx-build && CROSS=$host- "../libvpx-$libvpx/configure" --prefix="$prefix" \
  --target=x86_64-win64-gcc --enable-static --disable-shared --disable-examples --disable-tools \
  --disable-docs --disable-unit-tests --enable-vp9-highbitdepth --enable-runtime-cpu-detect \
  && make -j"$jobs" && make install)

(cd "opus-$opus" && ./configure --host=$host --prefix="$prefix" --enable-static --disable-shared \
  --disable-doc --disable-extra-programs CFLAGS="-O2 -D_FORTIFY_SOURCE=0" \
  && make -j"$jobs" && make install)

cat > cross.txt <<CROSS
[binaries]
c = '$CC'
cpp = '$CXX'
ar = '$AR'
strip = '$STRIP'
windres = '$host-windres'
nasm = 'nasm'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
CROSS
meson setup dav1d-build "dav1d-$dav1d" --cross-file cross.txt --prefix "$prefix" --libdir lib \
  --buildtype release -Ddefault_library=static -Denable_tools=false -Denable_tests=false
meson install -C dav1d-build

cmake -S svt-av1 -B svt-build -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=x86_64 \
  -DCMAKE_C_COMPILER="$CC" -DCMAKE_CXX_COMPILER="$CXX" -DCMAKE_RC_COMPILER="$host-windres" \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_INSTALL_LIBDIR=lib \
  -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_TESTING=OFF
cmake --build svt-build -j"$jobs"
cmake --install svt-build

hevc=(--disable-decoder=hevc)
if [ "${IMGSTOW_HEVC:-0}" = 1 ]; then hevc=(); fi
cd "ffmpeg-$ffmpeg"
./configure --prefix="$work/install" --arch=x86_64 --target-os=mingw32 --cross-prefix=$host- \
  --cc="$CC" --cxx="$CXX" --pkg-config=pkg-config --pkg-config-flags=--static \
  --enable-shared --disable-static --disable-doc --disable-debug --disable-ffplay \
  --disable-autodetect --disable-network --enable-w32threads --enable-mediafoundation --enable-d3d11va \
  --enable-libvpx --enable-libopus --enable-libdav1d --enable-libsvtav1 "${hevc[@]}" \
  --extra-cflags="-I$prefix/include" --extra-ldflags="-L$prefix/lib ${static[*]}" \
  || { tail -60 ffbuild/config.log; exit 1; }
grep -qx '#define FFMPEG_LICENSE "LGPL version 2.1 or later"' config.h
make -j"$jobs"
make install

package=$work/ffmpeg-windows-x64
mkdir -p "$package" "$work/sources"
cp "$work"/install/bin/{ffmpeg,ffprobe}.exe "$work"/install/bin/*.dll "$package/"
$STRIP --strip-unneeded "$package"/*.exe "$package"/*.dll
cd "$work"
mv ffmpeg.tar.xz "sources/ffmpeg-$ffmpeg.tar.xz"
mv libvpx.tar.gz "sources/libvpx-$libvpx.tar.gz"
mv opus.tar.gz "sources/opus-$opus.tar.gz"
mv dav1d.tar.xz "sources/dav1d-$dav1d.tar.xz"
git -C svt-av1 archive --prefix="SVT-AV1-$svtav1/" -o "$work/sources/SVT-AV1-$svtav1.tar.gz" HEAD
cp "$here/build-ffmpeg.sh" sources/
python3 "$here/../collect.py" sources "$package"
# Nothing but Windows' own DLLs may be missing from the folder.
for file in "$package"/*.exe "$package"/*.dll; do
  $host-objdump -p "$file" | sed -n 's/.*DLL Name: //p'
done | sort -fu > "$work/imports"
while read -r dll; do
  if [ -e "$package/$dll" ]; then continue; fi
  case ${dll,,} in
    lib*.dll) echo "missing: $dll"; exit 1 ;;
    *) echo "from Windows: $dll" ;;
  esac
done < "$work/imports"
rm -f "$out/ffmpeg-windows-x64.zip"
(cd "$work" && zip -qr "$out/ffmpeg-windows-x64.zip" ffmpeg-windows-x64)
tar -cf "$out/ffmpeg-windows-x64-sources.tar" -C sources .
ls -l "$out"
