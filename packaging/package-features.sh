#!/bin/sh
# Cargo features shared by the distribution recipes and CI. This does not
# select a target linker, native library builds, deployment floor or sysroot.
set -eu
# One argument is the shipping profile; keep a named minimal linkage
# path for diagnostics and platforms not yet release-qualified.
case "$#" in
    1) set -- cspice "$1" ;;
    2) ;;
    *) exit 2 ;;
esac
features=png-codec,toml-runtime,jpeg-turbo-codec,freetype-text,tiff-codec,gif-codec,pnm-codec
case "$2" in
    x86_64) features="$features,runtime-fma-resize" ;;
    arm64|aarch64) ;;
    *) printf 'Unsupported package architecture: %s\n' "$2" >&2; exit 2 ;;
esac
case "$1" in
    standard) ;;
    cspice) features="$features,cspice" ;;
    *) printf 'Unknown package profile: %s\n' "$1" >&2; exit 2 ;;
esac
printf '%s\n' "$features"
