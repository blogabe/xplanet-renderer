#!/bin/sh
# Run from the xplanet-renderer source tree. No install or packaging.
set -eu
for formula in cspice jpeg-turbo pkgconf; do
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
export PKG_CONFIG="$(brew --prefix pkgconf)/bin/pkg-config"
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ft=$(mktemp -d "${TMPDIR:-/tmp}/xplanet-dev-ft.XXXXXXXX")
trap 'rm -rf -- "$ft"' EXIT
trap 'exit 1' HUP INT TERM
read -r _ ft_archive < "$here/freetype-source.sha256"
source=${XPLANET_FREETYPE_SOURCE:-$PWD/native-source/$ft_archive}
sh "$here/prepare-freetype.sh" "$source" "$ft/install"
export PKG_CONFIG_PATH="$ft/install/lib/pkgconfig:$jpeg/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export FREETYPE2_STATIC=1 LIBZ_SYS_STATIC=1
features=$(sh "$here/package-features.sh" cspice "$(uname -m)")
cargo build --locked --release --bin xplanet --no-default-features --features "$features"

if [ -n "${XPLANET_TEST_DE440S:-}" ]; then
    test -r "$XPLANET_TEST_DE440S"
    cargo test --locked --release --no-default-features --features "$features" --test eclipse_2024 -- --include-ignored
fi
