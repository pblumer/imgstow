#!/usr/bin/env bash
# Builds libvips for macOS, Apple silicon and Intel in one (ADR 0074):
#   packaging/macos/build-vips.sh <output folder>
# Writes vips-macos-universal.tar.gz (programs, dylibs, licences,
# components.json) and vips-macos-universal-sources.tar.
# Needs Xcode's command line tools, cmake, meson, ninja, nasm, pkg-config.
# The same sources, patches and formats as in the Windows installer
# (packaging/windows/build-vips.sh); the options follow lovell/sharp-libvips.
# The LGPL libraries are separate dylibs, so that they can be replaced; the
# others are linked into them.
out=$(mkdir -p "${1:?usage: build-vips.sh <output folder>}" && cd "$1" && pwd)
source "$(dirname "$0")/common.sh"

fetch proxy-libintl-0.5.tar.gz f7a1cbd7579baaf575c66f9d99fb6295e9b0684a28b095967cfda17857595303 \
  https://github.com/frida/proxy-libintl/archive/0.5.tar.gz
fetch zlib-ng-2.3.3.tar.gz f9c65aa9c852eb8255b636fd9f07ce1c406f061ec19a2e7d508b318ca0c907d1 \
  https://github.com/zlib-ng/zlib-ng/archive/2.3.3.tar.gz
fetch libffi-3.8.2.tar.gz a699fda2b090c4b46cb79cf60c4dacfce480eb05742c0de66acf3af174a47f92 \
  https://github.com/libffi/libffi/releases/download/v3.8.2/libffi-3.8.2.tar.gz
fetch glib-2.91.0.tar.xz f1bd54b70a58aabd408adf9bb48c5e9e2dfa7894c4c5be26ba508f088a704dcf \
  https://download.gnome.org/sources/glib/2.91/glib-2.91.0.tar.xz
fetch expat-2.11.0.tar.xz 61e7614b602201c28a189dafee78f5bceaee192bbde46a930752ff09cf5542fa \
  https://github.com/libexpat/libexpat/releases/download/R_2_11_0/expat-2.11.0.tar.xz
fetch libexif-0.6.26.tar.xz 4a055ed6575e61ca46c3172be3c753cc16c9becd0f99ec71d58dd0e471476c0c \
  https://github.com/libexif/libexif/releases/download/v0.6.26/libexif-0.6.26.tar.xz
fetch lcms2-2.20.tar.gz 18ff5504fa9cc8a2b1f3591180d90ead16c8a2ea78e530523b46eab70e1ca6b9 \
  https://github.com/mm2/Little-CMS/releases/download/lcms2.20/lcms2-2.20.tar.gz
fetch libaom-3.15.3.tar.gz 12c01dc731ed7b5a999e28120b45bf58a002ba3435a4ba2cfbc1e084a27c9c04 \
  https://storage.googleapis.com/aom-releases/libaom-3.15.3.tar.gz
fetch libheif-1.23.7.tar.gz f7483e818503ea6224c8863e4a56ac02c7089021a98472c811c12aa19faf2475 \
  https://github.com/strukturag/libheif/releases/download/v1.23.7/libheif-1.23.7.tar.gz
fetch mozjpeg-0826579.tar.gz 375d19302f09dfa267651dcfd3ddb62862ab3a488862b6168ce755bb1a925860 \
  https://github.com/mozilla/mozjpeg/tarball/0826579
fetch libpng-1.6.59.tar.xz d80dd2a38a37f803cb9b6ac7b14bd6e74ddc3b654780a8380bdf93523fdb4389 \
  https://downloads.sourceforge.net/project/libpng/libpng16/1.6.59/libpng-1.6.59.tar.xz
fetch libwebp-1.6.0.tar.gz e4ab7009bf0629fd11982d4c2aa83964cf244cffba7347ecd39019a9e38c4564 \
  https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-1.6.0.tar.gz
fetch tiff-4.7.2.tar.xz 4996f0c4f93094719b1ca5c6279b20e588773ba8a247533e486416fb662ddb88 \
  https://download.osgeo.org/libtiff/tiff-4.7.2.tar.xz
fetch highway-1.4.0.tar.gz e72241ac9524bb653ae52ced768b508045d4438726a303f10181a38f764a453c \
  https://github.com/google/highway/archive/1.4.0.tar.gz
fetch uhdr-2.0.2.tar.gz aa8d193bb887c348c419780511dd03b374f4e07af8812b6d3f80c8537cf1ef2c \
  https://github.com/google/libultrahdr/archive/v2.0.2.tar.gz
fetch LibRaw-0.22.3.tar.gz 789f3c33466210a1a0907f747a97c715d21bbf4af712f257fcbbd90111b227e4 \
  https://www.libraw.org/data/LibRaw-0.22.3.tar.gz
fetch vips-8.19.0.tar.xz a2eb91459bd12bbe25c5a76e186efb410f56291bec4b8939a40f80228c153464 \
  https://github.com/libvips/libvips/releases/download/v8.19.0/vips-8.19.0.tar.xz
# The patches of the Windows build: GLib without GRegex (and so without
# PCRE), MozJPEG without its slow compression and with a fix of its SIMD code.
patches=https://raw.githubusercontent.com/libvips/build-win64-mxe/44e457a602120e178a501b4099c44ad40820a09e/build
fetch glib-2-without-gregex.patch 381bdbfeaa50e6f86462647ebdb5bc67083be917d202747ee7886a80e27893ac \
  $patches/patches/glib-2-without-gregex.patch
fetch mozjpeg-4-fixes.patch f46fa20fedbc9af1cae3ae7346232afad29337f29c4b0056466957667bf06563 \
  $patches/plugins/mozjpeg/patches/mozjpeg-4-fixes.patch
fetch mozjpeg-4-pr-453.patch 3ddb71285d43dde5c75a0080cc62cbc158d32359af132b8314e76b85b9205764 \
  $patches/plugins/mozjpeg/patches/mozjpeg-4-pr-453.patch

for a in "${archs[@]}"; do
  begin_arch "$a"

  unpack proxy-libintl-0.5.tar.gz proxy-libintl
  meson_install static

  unpack zlib-ng-2.3.3.tar.gz zlib-ng
  cmake_install -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTING=OFF -DZLIB_COMPAT=ON

  unpack libffi-3.8.2.tar.gz libffi
  configure_install --enable-static --disable-shared --disable-builddir --disable-multi-os-directory \
    --disable-raw-api --disable-structs --disable-docs

  unpack glib-2.91.0.tar.xz glib
  patch -p1 < "$sources/glib-2-without-gregex.patch"
  # gvdb comes with GLib's archive.
  meson_install shared --force-fallback-for=gvdb -Dintrospection=disabled -Dnls=disabled -Dsysprof=disabled \
    -Dtests=false -Dglib_assert=false -Dglib_checks=false -Dglib_debug=disabled -Dbsymbolic_functions=false

  unpack expat-2.11.0.tar.xz expat
  configure_install --enable-static --disable-shared --without-xmlwf --without-docbook --without-examples --without-tests

  unpack libexif-0.6.26.tar.xz libexif
  configure_install --enable-shared --disable-static --disable-nls --disable-docs \
    --without-libiconv-prefix --without-libintl-prefix

  unpack lcms2-2.20.tar.gz lcms2
  meson_install static -Dtests=disabled

  unpack libaom-3.15.3.tar.gz aom
  # It does not compile for CMAKE_OSX_ARCHITECTURES alone; its own toolchain
  # files pass -arch as well.
  cmake_install -DCMAKE_C_FLAGS="$flags -arch $arch" -DCMAKE_CXX_FLAGS="$flags -arch $arch" \
    -DCMAKE_ASM_FLAGS="-arch $arch" -DBUILD_SHARED_LIBS=OFF -DENABLE_DOCS=0 -DENABLE_TESTS=0 -DENABLE_TESTDATA=0 -DENABLE_TOOLS=0 \
    -DENABLE_EXAMPLES=0 -DCONFIG_PIC=1 -DENABLE_NASM=1 -DCONFIG_WEBM_IO=0

  unpack libheif-1.23.7.tar.gz libheif
  # AV1 only (AVIF): no HEVC, H.264 or other codec.
  cmake_install -DBUILD_SHARED_LIBS=ON -DBUILD_DOCUMENTATION=OFF -DBUILD_TESTING=OFF -DWITH_EXAMPLES=OFF \
    -DWITH_GDK_PIXBUF=OFF -DENABLE_PLUGIN_LOADING=OFF -DWITH_LIBDE265=OFF -DWITH_X265=OFF -DWITH_X264=OFF \
    -DWITH_OpenH264_DECODER=OFF -DWITH_LIBSHARPYUV=OFF -DWITH_AOM_DECODER=ON -DWITH_AOM_ENCODER=ON

  unpack mozjpeg-0826579.tar.gz mozjpeg
  patch -p1 < "$sources/mozjpeg-4-fixes.patch"
  patch -p1 < "$sources/mozjpeg-4-pr-453.patch"
  cmake_install -DBUILD_SHARED_LIBS=OFF -DWITH_JPEG8=1 -DWITH_TURBOJPEG=OFF -DPNG_SUPPORTED=OFF

  unpack libpng-1.6.59.tar.xz libpng
  configure_install --enable-static --disable-shared --disable-tools

  unpack libwebp-1.6.0.tar.gz libwebp
  configure_install --enable-static --disable-shared --enable-libwebpmux --enable-libwebpdemux \
    --disable-gl --disable-sdl --disable-png --disable-jpeg --disable-tiff --disable-gif --disable-wic

  unpack tiff-4.7.2.tar.xz tiff
  cmake_install -DBUILD_SHARED_LIBS=OFF -Dtiff-contrib=OFF -Dtiff-cxx=OFF -Dtiff-docs=OFF -Dtiff-tests=OFF \
    -Dtiff-tools=OFF -Dtiff-opengl=OFF -Dmdi=OFF -Djbig=OFF -Dlerc=OFF -Dlibdeflate=OFF -Dlzma=OFF \
    -Dold-jpeg=OFF -Dpixarlog=OFF -Dzstd=OFF -Dwebp=OFF

  unpack highway-1.4.0.tar.gz highway
  cmake_install -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTING=OFF -DHWY_ENABLE_CONTRIB=OFF -DHWY_ENABLE_EXAMPLES=OFF \
    -DHWY_ENABLE_TESTS=OFF

  unpack uhdr-2.0.2.tar.gz uhdr
  # It installs nothing in a cross build otherwise.
  sed -i '' 's/CMAKE_CROSSCOMPILING AND UHDR_ENABLE_INSTALL/FALSE/' CMakeLists.txt
  cmake_install -DBUILD_SHARED_LIBS=OFF -DUHDR_BUILD_EXAMPLES=OFF -DUHDR_ENABLE_HEIF=OFF -DUHDR_MAX_DIMENSION=65500

  unpack LibRaw-0.22.3.tar.gz libraw
  configure_install --enable-shared --disable-static --disable-examples --disable-openmp --disable-jasper \
    --enable-jpeg --enable-zlib --enable-lcms

  # macOS has libc++ only.
  sed -i '' 's/-lstdc++/-lc++/g' "$prefix"/lib/pkgconfig/*.pc

  unpack vips-8.19.0.tar.xz vips
  meson_install shared -Dauto_features=enabled -Dexamples=false -Dman=false -Dpo=false -Dtests=false \
    -Dcplusplus=false -Dintrospection=disabled -Dmodules=disabled \
    -Dheif-module=disabled -Djpeg-xl-module=disabled -Dmagick-module=disabled -Dopenslide-module=disabled \
    -Dpoppler-module=disabled \
    -Dcfitsio=disabled -Dcgif=disabled -Dfftw=disabled -Dfontconfig=disabled -Darchive=disabled \
    -Dimagequant=disabled -Djpeg-xl=disabled -Dmagick=disabled -Dmatio=disabled -Dnifti=disabled \
    -Dopenexr=disabled -Dopenjpeg=disabled -Dopenslide=disabled -Dorc=disabled -Dpangocairo=disabled \
    -Dpdfium=disabled -Dpoppler=disabled -Dquantizr=disabled -Drsvg=disabled -Dspng=disabled \
    -Dqoi=false -Danalyze=false -Dradiance=false
done

package vips vips vipsheader vipsthumbnail
