#!/bin/sh
set -eu
[ "$#" -ge 1 ] && [ "$#" -le 2 ] || exit 2
case "${2-}" in
    ''|--with-cspice) ;;
    --without-cspice)
        printf '%s\n' 'The installable package requires CSPICE. Use a standalone Cargo build for diagnostics without it.' >&2
        exit 2
        ;;
    *) exit 2 ;;
esac
case "$1" in /*) dest=$1 ;; *) exit 2 ;; esac
[ "$(uname -s)" = Darwin ]
cd "$(dirname "$0")"
export MACOSX_DEPLOYMENT_TARGET=15.0
export CARGO_TARGET_DIR="$PWD/target"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
if [ -z "${CSPICE_LIB_DIR:-}" ] || [ ! -r "$CSPICE_LIB_DIR/libcspice.a" ]; then
    printf '%s\n' 'CSPICE is part of the full build. Set CSPICE_LIB_DIR to the directory containing libcspice.a.' >&2
    exit 1
fi
features=$(sh ./package-features.sh "$(uname -m)")
# Build the release-pinned engine, not whatever FreeType happens to be installed.
ft=$(mktemp -d "${TMPDIR:-/tmp}/xplanet-release-ft.XXXXXXXX")
trap 'rm -rf -- "$ft"' EXIT
trap 'exit 1' HUP INT TERM
read -r _ ft_archive < ./freetype-source.sha256
sh ./prepare-freetype.sh "$PWD/native-source/$ft_archive" "$ft/install"
export PKG_CONFIG_PATH="$ft/install/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export FREETYPE2_STATIC=1 LIBZ_SYS_STATIC=1
. ./packaging/release-rust-paths.sh
xp_release_rust_paths "$CARGO_TARGET_DIR" "$PWD" "$ft" "${CARGO_HOME:-$HOME/.cargo}"
. ./packaging/release-profile.sh
xp_release_profile "$(rustc --print host-tuple)"
cargo build --offline --locked --release --bin xplanet --no-default-features --features "$features"
# Apple's Intel linker can retain absolute object paths in its debug map
# even when Rust source locations are remapped. Drop that map before scanning.
if [ "$(uname -m)" = x86_64 ]; then
    /usr/bin/xcrun strip -S target/release/xplanet
fi
XP_SWIFT_TARGET="$(uname -m)-apple-macos15.0" sh launcher/presenters/macos/build.sh "$PWD/presenter-build"
XP_RELEASE_SCAN_ROOT="$PWD" sh packaging/check-release-paths.sh \
    target/release/xplanet presenter-build/xplanet-desktop
install -d "$dest/bin" "$dest/share/xplanet" "$dest/share/doc/xplanet2" "$dest/share/man/man1"
install -m 755 target/release/xplanet "$dest/bin/xplanet2"
target/release/xplanet --generate-man > "$dest/share/man/man1/xplanet2.1"
grep -q '^\.TH XPLANET2 1 ' "$dest/share/man/man1/xplanet2.1"
install -m 755 presenter-build/xplanet-desktop "$dest/bin/xplanet-desktop"
cp -R payload/. "$dest/share/xplanet/"
install -m 644 LICENSE "$dest/share/doc/xplanet2/RENDERER-LICENSE"
install -m 644 launcher/presenters/macos/COPYING "$dest/share/doc/xplanet2/PRESENTER-LICENSE"
install -m 644 launcher/LICENSE "$dest/share/doc/xplanet2/LAUNCHER-REPOSITORY-LICENSE"
install -m 644 PACKAGE-PINS "$dest/share/doc/xplanet2/PACKAGE-PINS"
install -m 644 launcher/LICENSE-NOTICE.md "$dest/share/doc/xplanet2/LAUNCHER-LICENSE-NOTICE.md"
if [ -f launcher/LICENSES/MIT.txt ]; then
    install -m 644 launcher/LICENSES/MIT.txt "$dest/share/doc/xplanet2/LAUNCHER-HISTORICAL-MIT-LICENSE"
fi
cp -R THIRD-PARTY-NOTICES "$dest/share/doc/xplanet2/"
install -m 644 packaging/CSPICE-NOTICE.md "$dest/share/doc/xplanet2/CSPICE-NOTICE.md"
