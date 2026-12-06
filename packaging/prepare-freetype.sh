#!/bin/sh
# Build the verified FreeType input without a system FreeType dependency.
set -eu
[ "$#" -eq 2 ] || exit 2
case "$1" in /*) archive=$1 ;; *) exit 2 ;; esac
case "$2" in /*) prefix=$2 ;; *) exit 2 ;; esac
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
read -r expected filename < "$here/freetype-source.sha256"
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum "$archive")
else
    actual=$(shasum -a 256 "$archive")
fi
[ "${actual%% *}" = "$expected" ] || { echo 'FreeType source checksum mismatch' >&2; exit 1; }

scratch=$(mktemp -d "${TMPDIR:-/tmp}/xplanet-freetype.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
trap 'exit 1' HUP INT TERM
tar -xf "$archive" -C "$scratch"
src="$scratch/${filename%.tar.xz}"
case "$(uname -s)" in
    MINGW*)
        # Native GNU Windows uses MinGW CMake, Ninja and GCC, not MSVC.
        cmake -S "$(cygpath -m "$src")" -B "$(cygpath -m "$scratch/build")" -G Ninja \
            -DCMAKE_C_COMPILER="$(cygpath -m "$(command -v gcc)")" \
            -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$(cygpath -m "$prefix")" \
            -DCMAKE_INSTALL_LIBDIR=lib -DBUILD_SHARED_LIBS=OFF \
            -DFT_DISABLE_BROTLI=ON -DFT_DISABLE_BZIP2=ON -DFT_DISABLE_HARFBUZZ=ON \
            -DFT_DISABLE_PNG=ON -DFT_DISABLE_ZLIB=ON
        cmake --build "$(cygpath -m "$scratch/build")" --target install --parallel "${XP_FREETYPE_JOBS:-2}"
        ;;
    Darwin|Linux)
        cd "$src"
        ./configure --prefix="$prefix" --enable-static --disable-shared \
            --without-brotli --without-bzip2 --without-harfbuzz --without-png --without-zlib
        make -j "${XP_FREETYPE_JOBS:-2}"
        make install
        ;;
    *) echo 'Use the pinned native sysroot recipe for this target' >&2; exit 2 ;;
esac
test -f "$prefix/lib/libfreetype.a"
test -f "$prefix/lib/pkgconfig/freetype2.pc"
