#!/usr/bin/env bash
# Builds FFmpeg for macOS, Apple silicon and Intel in one (ADR 0074):
#   packaging/macos/build-ffmpeg.sh <output folder>
# Writes ffmpeg-macos-universal.tar.gz (programs, dylibs, licences,
# components.json) and ffmpeg-macos-universal-sources.tar.
# Needs Xcode's command line tools, cmake, meson, ninja, nasm, pkg-config.
# LGPL only, the same sources as for Windows (packaging/windows); H.264 is
# encoded by macOS (VideoToolbox) and HEVC is left out.
out=$(mkdir -p "${1:?usage: build-ffmpeg.sh <output folder>}" && cd "$1" && pwd)
source "$(dirname "$0")/common.sh"

svtav1_commit=e3d63405f9ba8219913a7276c2c47d10e5d022fe # 4.3.0
fetch ffmpeg-8.1.4.tar.xz 8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac \
  https://ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz
fetch libvpx-1.17.0.tar.gz 1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a \
  https://github.com/webmproject/libvpx/archive/refs/tags/v1.17.0.tar.gz
fetch opus-1.6.1.tar.gz 6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1 \
  https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz
fetch dav1d-1.5.5.tar.xz ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e \
  https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz
git init -q "$work/svt-av1"
git -C "$work/svt-av1" fetch -q --depth 1 https://gitlab.com/AOMediaCodec/SVT-AV1.git "$svtav1_commit"
git -C "$work/svt-av1" archive --prefix=SVT-AV1-4.3.0/ -o "$sources/SVT-AV1-4.3.0.tar.gz" FETCH_HEAD

for a in "${archs[@]}"; do
  begin_arch "$a"

  unpack libvpx-1.17.0.tar.gz libvpx
  mkdir imgstow-build
  # darwin21 is macOS 12.
  (cd imgstow-build && CC=clang CXX=clang++ LD=clang++ AS=$([ "$arch" = x86_64 ] && echo nasm || echo clang) \
    ../configure --prefix="$prefix" --target="$arch-darwin21-gcc" --enable-static --disable-shared --enable-pic \
    --disable-examples --disable-tools --disable-docs --disable-unit-tests --enable-vp9-highbitdepth \
    --enable-runtime-cpu-detect || { tail -40 config.log; exit 1; }
    make && make install)

  unpack opus-1.6.1.tar.gz opus
  configure_install --enable-static --disable-shared --disable-doc --disable-extra-programs

  unpack dav1d-1.5.5.tar.xz dav1d
  meson_install static -Denable_tools=false -Denable_tests=false

  unpack SVT-AV1-4.3.0.tar.gz svt-av1
  cmake_install -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_TESTING=OFF

  unpack ffmpeg-8.1.4.tar.xz ffmpeg
  ./configure --prefix="$prefix" --install-name-dir="$prefix/lib" --enable-cross-compile \
    --arch="$arch" --target-os=darwin --cc="clang -arch $arch" --cxx="clang++ -arch $arch" \
    --pkg-config=pkg-config --pkg-config-flags=--static \
    --enable-shared --disable-static --disable-doc --disable-debug --disable-ffplay \
    --disable-autodetect --disable-network --enable-pthreads --enable-videotoolbox \
    --enable-libvpx --enable-libopus --enable-libdav1d --enable-libsvtav1 --disable-decoder=hevc \
    --extra-cflags="-I$prefix/include" --extra-ldflags="$ldflags" \
    || { tail -60 ffbuild/config.log; exit 1; }
  grep -qx '#define FFMPEG_LICENSE "LGPL version 2.1 or later"' config.h
  make
  make install
done

package ffmpeg ffmpeg ffprobe
