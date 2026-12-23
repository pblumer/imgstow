# Shared by build-vips.sh and build-ffmpeg.sh (ADR 0074); sourced, not run.
# Everything is built once per architecture with the same options, as a cross
# build in both cases: the result does not depend on the runner's processor.
set -euo pipefail

archs=(arm64 x86_64)
# The oldest macOS the app runs on (apps/desktop/tauri.conf.json).
export MACOSX_DEPLOYMENT_TARGET=12.0
jobs=$(sysctl -n hw.logicalcpu)
export MAKEFLAGS=-j$jobs
# Homebrew's libraries on the runner must not get into the build.
unset PKG_CONFIG_PATH CPATH LIBRARY_PATH CFLAGS CXXFLAGS CPPFLAGS LDFLAGS

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mktemp -d)
work=$(cd "$work" && pwd -P)
trap 'rm -rf "$work"' EXIT
sources=$work/sources
mkdir -p "$sources"

fetch() { # <file> <sha256> <url>
  curl -fsSL --retry 5 --retry-all-errors -o "$sources/$1" "$3"
  echo "$2  $sources/$1" | shasum -a 256 -c -
}

unpack() { # <file> <folder>: a fresh copy of the source, and into it
  rm -rf "${build:?}/$2"
  mkdir -p "$build/$2"
  tar -xf "$sources/$1" -C "$build/$2" --strip-components 1
  cd "$build/$2"
}

begin_arch() { # <arm64|x86_64>
  arch=$1
  build=$work/build-$arch
  prefix=$work/prefix-$arch
  mkdir -p "$build" "$prefix/lib/pkgconfig"
  case $arch in
    arm64) cpu=aarch64 ;;
    x86_64) cpu=x86_64 ;;
  esac
  host=$cpu-apple-darwin
  # A function newer than the deployment target is an error, not a crash on
  # an older macOS.
  flags="-O2 -fPIC -Werror=unguarded-availability-new"
  ldflags="-L$prefix/lib -Wl,-dead_strip -Wl,-headerpad_max_install_names"
  export PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig
  export PREFIX_FOR_CMAKE=$prefix
  cat > "$build/toolchain.cmake" <<CMAKE
set(CMAKE_SYSTEM_NAME Darwin)
set(CMAKE_SYSTEM_PROCESSOR $arch)
set(CMAKE_C_COMPILER clang)
set(CMAKE_CXX_COMPILER clang++)
set(CMAKE_FIND_ROOT_PATH $prefix)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
CMAKE
  local args="['-arch', '$arch', '-I$prefix/include', '-O2', '-Werror=unguarded-availability-new']"
  local link="['-arch', '$arch', '-L$prefix/lib', '-Wl,-dead_strip', '-Wl,-headerpad_max_install_names']"
  cat > "$build/cross.txt" <<MESON
[binaries]
c = 'clang'
cpp = 'clang++'
objc = 'clang'
objcpp = 'clang++'
ar = 'ar'
strip = ['strip', '-x']
nasm = 'nasm'
pkg-config = ['pkg-config', '--static']
[built-in options]
c_args = $args
cpp_args = $args
objc_args = $args
objcpp_args = $args
c_link_args = $link
cpp_link_args = $link
objc_link_args = $link
objcpp_link_args = $link
wrap_mode = 'nofallback'
[properties]
needs_exe_wrapper = true
have_c99_vsnprintf = true
have_c99_snprintf = true
have_unix98_printf = true
have_strlcpy = true
growing_stack = false
va_val_copy = $([ "$arch" = arm64 ] && echo true || echo false)
[host_machine]
system = 'darwin'
subsystem = 'macos'
kernel = 'xnu'
cpu_family = '$cpu'
cpu = '$cpu'
endian = 'little'
MESON
}

cmake_install() { # <options...>, in the source folder
  # The architecture is not in the toolchain file: projects made for CMake
  # before 3.21 lose it there (policy CMP0126) and build for the runner.
  cmake -G Ninja -S . -B imgstow-build -DCMAKE_TOOLCHAIN_FILE="$build/toolchain.cmake" \
    -DCMAKE_OSX_ARCHITECTURES:STRING="$arch" -DCMAKE_OSX_DEPLOYMENT_TARGET:STRING="$MACOSX_DEPLOYMENT_TARGET" \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_INSTALL_NAME_DIR="$prefix/lib" -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags" \
    -DCMAKE_SHARED_LINKER_FLAGS="$ldflags" -DCMAKE_EXE_LINKER_FLAGS="$ldflags" "$@"
  cmake --build imgstow-build -j "$jobs"
  cmake --install imgstow-build
}

configure_install() { # <options...>, in the source folder
  ./configure --host="$host" --prefix="$prefix" --disable-dependency-tracking \
    CC="clang -arch $arch" CXX="clang++ -arch $arch" CFLAGS="$flags" CXXFLAGS="$flags" \
    CPPFLAGS="-I$prefix/include" LDFLAGS="$ldflags" "$@"
  make
  make install
}

meson_install() { # <static|shared> <options...>, in the source folder
  local kind=$1
  shift
  meson setup imgstow-build --cross-file "$build/cross.txt" --prefix "$prefix" --libdir lib \
    --buildtype release --default-library "$kind" "$@"
  meson compile -C imgstow-build -j "$jobs"
  meson install -C imgstow-build
}

package() { # <vips|ffmpeg> <program...>: both architectures in one, and the sources
  local name=$1-macos-universal
  shift
  cd "$work"
  python3 "$here/bundle.py" "$work/$name" "$work" "$@"
  cp "$here"/{common.sh,bundle.py,build-vips.sh,build-ffmpeg.sh} "$sources/"
  python3 "$here/../collect.py" "$sources" "$work/$name"
  mkdir -p "$out"
  # A tar file keeps the programs executable; artifacts of GitHub do not.
  tar -czf "$out/$name.tar.gz" -C "$work" "$name"
  tar -cf "$out/$name-sources.tar" -C "$sources" .
  ls -l "$out" "$work/$name"
}
