#!/bin/sh
# Source this and call it with the Rust target just before the Cargo build of
# a package. One optimized unit without symbols is much smaller but slower to
# compile, so daily builds and tests keep Cargo's default release profile.
xp_release_profile() {
    case "${1:-}" in
        # Static FreeType calls __isPlatformVersionAtLeast from Rust's standard
        # library. Link-time optimization drops it, and the link then fails.
        *-apple-darwin) CARGO_PROFILE_RELEASE_LTO=off ;;
        *-linux-*|*-windows-*) CARGO_PROFILE_RELEASE_LTO=fat ;;
        *) printf '%s\n' 'The release profile requires a supported Rust target.' >&2; return 2 ;;
    esac
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
    CARGO_PROFILE_RELEASE_STRIP=symbols
    export CARGO_PROFILE_RELEASE_LTO CARGO_PROFILE_RELEASE_CODEGEN_UNITS CARGO_PROFILE_RELEASE_STRIP
}
