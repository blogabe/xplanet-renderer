#!/bin/sh
# Source this just before the Cargo build of a package. One optimized unit
# without symbols is much smaller but slower to compile, so daily builds and
# tests keep Cargo's default release profile.
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_STRIP=symbols
# On macOS the static FreeType calls __isPlatformVersionAtLeast from Rust's
# standard library. Link-time optimization drops it, and the link then fails.
if [ "$(uname -s)" = Darwin ]; then
    export CARGO_PROFILE_RELEASE_LTO=off
else
    export CARGO_PROFILE_RELEASE_LTO=fat
fi
