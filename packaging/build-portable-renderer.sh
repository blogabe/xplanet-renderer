#!/bin/sh
# Run from the assembled source tree with the target toolchain and pinned
# native libraries configured by the platform recipe.
set -eu
[ "$#" -eq 1 ] || { printf '%s\n' 'Usage: build-portable-renderer.sh TARGET' >&2; exit 2; }
target=$1
case "$target" in
    x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu) suffix= ;;
    x86_64-pc-windows-gnu|aarch64-pc-windows-gnullvm) suffix=.exe ;;
    *) printf '%s\n' 'Unsupported portable renderer target.' >&2; exit 2 ;;
esac
[ -r "${CSPICE_LIB_DIR:?Set CSPICE_LIB_DIR}/libcspice.a" ]
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
. ./packaging/release-rust-paths.sh
xp_release_rust_paths "$CARGO_TARGET_DIR" "$PWD" "${CARGO_HOME:-$HOME/.cargo}"
features=$(sh packaging/package-features.sh "${target%%-*}")
cargo build --target "$target" --offline --locked --release --bin xplanet --no-default-features --features "$features"
XP_RELEASE_SCAN_ROOT="$PWD" sh packaging/check-release-paths.sh \
    "$CARGO_TARGET_DIR/$target/release/xplanet$suffix"
