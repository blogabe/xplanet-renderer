#!/bin/sh
# Source this just before the Cargo build of a package. One optimized unit
# without symbols is about a third smaller but slower to compile, so daily
# builds and tests keep Cargo's default release profile.
export CARGO_PROFILE_RELEASE_LTO=fat
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_STRIP=symbols
