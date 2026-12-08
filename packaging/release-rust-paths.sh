#!/bin/sh
# Source this in a release recipe after removing caller-controlled Rust flags.
# Longer/specific roots must precede broader roots when passed by the caller.
xp_release_rust_paths() {
    xp_sep=$(printf '\037')
    CARGO_ENCODED_RUSTFLAGS=
    xp_index=0
    for xp_root do
        case "$xp_root" in
            /*) ;;
            *) printf '%s\n' 'Release path remapping requires absolute roots.' >&2; return 2 ;;
        esac
        case "$xp_root" in
            /|*"$xp_sep"*|*=*)
                printf '%s\n' 'Unsupported release path remapping root.' >&2; return 2 ;;
        esac
        xp_index=$((xp_index + 1))
        # Rust applies the last matching prefix. Add specific mappings last.
        xp_flag="--remap-path-prefix=$xp_root=/xplanet-build/root-$xp_index"
        CARGO_ENCODED_RUSTFLAGS="$xp_flag${CARGO_ENCODED_RUSTFLAGS:+$xp_sep$CARGO_ENCODED_RUSTFLAGS}"
        if [ -d "$xp_root" ]; then
            xp_real=$(CDPATH='' cd -- "$xp_root" && pwd -P) || return 2
            if [ "$xp_real" != "$xp_root" ]; then
                xp_flag="--remap-path-prefix=$xp_real=/xplanet-build/root-$xp_index"
                CARGO_ENCODED_RUSTFLAGS="$xp_flag$xp_sep$CARGO_ENCODED_RUSTFLAGS"
            fi
        fi
    done
    export CARGO_ENCODED_RUSTFLAGS
}
