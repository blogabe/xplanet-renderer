#!/bin/sh
# Build the N0067 static C library with the renderer's target C toolchain.
# No upstream build scripts or precompiled objects are executed or used.
set -eu
[ "$#" -eq 3 ] || {
    printf '%s\n' 'Usage: prepare-cspice.sh ARCHIVE ABSOLUTE_OUTPUT linux|windows' >&2
    exit 2
}
archive=$1
out=$2
case "$out" in /*) ;; *) exit 2 ;; esac
# MSYS hands native tools paths through its normal argument conversion.
case "$3" in
    linux) entry=cspice.tar.Z ;;
    windows) entry=cspice.zip ;;
    *) exit 2 ;;
esac
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
expected=$(awk -v name="$entry" '$2 == name {print $1}' "$here/cspice-source.sha256")
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum "$archive")
else
    actual=$(shasum -a 256 "$archive")
fi
[ "${actual%% *}" = "$expected" ] || {
    printf '%s\n' 'CSPICE source archive checksum mismatch' >&2
    exit 1
}
mkdir "$out"
work=$(mktemp -d "${TMPDIR:-/tmp}/xplanet-cspice.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
case "$3" in
    linux) tar -xf "$archive" -C "$work" cspice/src/cspice ;;
    windows) unzip -q "$archive" 'cspice/src/cspice/*' -d "$work" ;;
esac
src="$work/cspice/src/cspice"
if [ "$3" = linux ]; then
    grep -q '^   #define   CSPICE_MAC_OSX_INTEL_64BIT_GCC$' "$src/SpiceZpl.h"
    sed 's|^   #define   CSPICE_MAC_OSX_INTEL_64BIT_GCC$|   #define   CSPICE_PC_LINUX_64BIT_GCC /* Xplanet: select the Linux LP64 target. */|' \
        "$src/SpiceZpl.h" > "$work/SpiceZpl.h"
    mv "$work/SpiceZpl.h" "$src/SpiceZpl.h"
fi
cd "$src"
case "$3" in
    linux) "${CC:-cc}" -c -O2 -std=gnu89 -fPIC ./*.c ;;
    windows)
        # Keep the upstream Visual C package's LLP64 target and its DOS
        # clock fallback. Its build also compiles zzsecprt without optimization.
        mv zzsecprt.c zzsecprt.tmp
        "${CC:-cc}" -c -O2 -std=gnu89 -DMSDOS -DOMIT_BLANK_CC -DNON_ANSI_STDIO ./*.c
        mv zzsecprt.tmp zzsecprt.c
        "${CC:-cc}" -c -O0 -std=gnu89 -DMSDOS -DOMIT_BLANK_CC zzsecprt.c
        ;;
esac
"${AR:-ar}" crs "$out/libcspice.a" ./*.o
