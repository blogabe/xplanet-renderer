#!/bin/sh
# Run from the xplanet-renderer source tree. No install or packaging.
set -eu
for formula in cspice freetype jpeg-turbo pkgconf; do
    if ! brew list --versions "$formula" >/dev/null; then
        printf 'Missing Homebrew prerequisite: %s\n' "$formula" >&2
        exit 1
    fi
done

export CSPICE_LIB_DIR="$(brew --prefix cspice)/lib"
test -r "$CSPICE_LIB_DIR/libcspice.a" || {
    printf 'Homebrew libcspice.a not found: %s\n' "$CSPICE_LIB_DIR" >&2
    exit 1
}
jpeg="$(brew --prefix jpeg-turbo)"
ft="$(brew --prefix freetype)"
export PKG_CONFIG="$(brew --prefix pkgconf)/bin/pkg-config"
export PKG_CONFIG_PATH="$jpeg/lib/pkgconfig:$ft/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
features=$(sh "$(dirname "$0")/package-features.sh" cspice "$(uname -m)")
cargo build --locked --release --bin xplanet --no-default-features --features "$features"

if [ -n "${XPLANET_TEST_DE440S:-}" ]; then
    test -r "$XPLANET_TEST_DE440S"
    cargo test --locked --release --no-default-features --features "$features" --test eclipse_2024 -- --include-ignored
fi
