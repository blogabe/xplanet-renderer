#!/bin/sh
# Rebuild the LLVM-MinGW static ARM64 unwinder with stable source locations.
# See packaging/README.md for the trusted source and toolchain inputs.
set -eu
[ "$#" -eq 3 ] || {
    printf '%s\n' 'Usage: build-windows-arm64-unwind.sh LLVM_SOURCE_TAR LLVM_MINGW_PREFIX NEW_OUTPUT_DIR' >&2
    exit 2
}
archive=$1
tool=$(CDPATH='' cd -- "$2" && pwd -P)/bin
out=$3
case "$out" in /*) ;; *) exit 2 ;; esac
[ ! -e "$out" ] && [ ! -L "$out" ]
revision=6532c21545b74e8dbc62183785d397da73e2442e
digest=ab9c60a52dc3ab0556174841efb5c0bcd7f39f40df7a61e428f415960e2c55b8
cc="$tool/aarch64-w64-mingw32-clang"
"$cc" --version | grep -F "$revision" >/dev/null
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/xp-libunwind.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
trap 'exit 1' HUP INT TERM
scratch=$(CDPATH='' cd -- "$scratch" && pwd -P)
mkdir "$scratch/source"
python3 -B - "$archive" "$digest" "$revision" "$scratch/source" <<'PYTHON'
import hashlib
import sys
import tarfile

archive, expected, revision, destination = sys.argv[1:]
prefix = f"llvm-project-{revision}/"
keep = ("libunwind/", "cmake/", "runtimes/", "llvm/cmake/", "llvm/include/llvm/Config/")
with open(archive, "rb") as source:
    if hashlib.file_digest(source, "sha256").hexdigest() != expected:
        sys.exit("LLVM source archive SHA-256 mismatch")
    source.seek(0)
    with tarfile.open(fileobj=source, mode="r|gz") as tree:
        for member in tree:
            if member.name.startswith(prefix):
                relative = member.name[len(prefix):]
                if relative.startswith(keep) or relative == "llvm/LICENSE.TXT":
                    member.name = relative
                    tree.extract(member, destination, filter="data")
PYTHON
# Match LLVM-MinGW's ARM64 configuration and add only source path remapping.
# TOOL flags are arguments to CMake, not shell-expanded compiler commands.
opt="-mguard=cf -ffile-prefix-map=\"$scratch/source\"=/llvm-project"
cmake -S "$scratch/source/runtimes" -B "$scratch/build" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_C_COMPILER_WORKS=TRUE -DCMAKE_CXX_COMPILER_WORKS=TRUE \
    -DCMAKE_C_COMPILER="$cc" -DCMAKE_CXX_COMPILER="$cc++" \
    -DCMAKE_CXX_COMPILER_TARGET=aarch64-w64-windows-gnu \
    -DCMAKE_AR="$tool/llvm-ar" -DCMAKE_RANLIB="$tool/llvm-ranlib" \
    -DLLVM_ENABLE_RUNTIMES=libunwind -DLLVM_INCLUDE_TESTS=OFF \
    -DLIBUNWIND_USE_COMPILER_RT=TRUE -DLIBUNWIND_ENABLE_SHARED=OFF -DLIBUNWIND_ENABLE_STATIC=ON \
    -DLIBUNWIND_INCLUDE_TESTS=OFF -DCMAKE_C_FLAGS_INIT="$opt" -DCMAKE_CXX_FLAGS_INIT="$opt"
cmake --build "$scratch/build" --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}"
XP_RELEASE_SCAN_ROOT="$scratch" sh "$here/check-release-paths.sh" "$scratch/build/lib/libunwind.a"
mkdir "$out"
install -m 644 "$scratch/build/lib/libunwind.a" "$out/libunwind.a"
install -m 644 "$scratch/source/libunwind/LICENSE.TXT" "$out/LICENSE-libunwind.txt"
