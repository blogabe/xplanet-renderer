#!/bin/sh
set -eu
here=$(CDPATH='' cd -- "$(dirname "$0")" && pwd -P)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/xp-release-paths.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$tmp/candidate work"
file="$tmp/candidate work/renderer"
check() { XP_RELEASE_SCAN_ROOT="$tmp/candidate work" sh "$here/check-release-paths.sh" "$@"; }

printf '\000/xplanet-build/root-1/src/main.rs\000/rustc/hash/library/core/src/lib.rs\000' > "$file"
check "$file"
for token in '/Users/test-only/src/main.rs' '/home/test-only/src/main.rs' \
    'C:\Users\test-only\main.rs' '/private/var/folders/dummy/tool/build.o' '/tmp/build-tool/object.o' \
    "$tmp/candidate work/source.rs"; do
    printf '\000%s\000' "$token" > "$file"
    if check "$file" > "$tmp/log" 2>&1; then
        printf '%s\n' 'Scanner accepted a planted build path.' >&2
        exit 1
    fi
    grep -Fx 'Build path found in renderer' "$tmp/log" >/dev/null
done
# This root is not in the generic /tmp, /home, /Users scanner rules.
printf '\000/opt/xplanet build fixture/source.rs\000' > "$file"
if XP_RELEASE_SCAN_ROOT='/opt/xplanet build fixture' sh "$here/check-release-paths.sh" "$file" > "$tmp/log" 2>&1; then
    printf '%s\n' 'Scanner accepted an explicit additional build root.' >&2
    exit 1
fi
grep -Fx 'Build path found in renderer' "$tmp/log" >/dev/null

if check "$tmp/missing" >/dev/null 2>&1; then
    printf '%s\n' 'Scanner accepted a missing file.' >&2
    exit 1
fi

# Run the same Cargo release profile against a build root containing spaces.
. "$here/release-rust-paths.sh"
project="$tmp/candidate work"
mkdir "$project/src"
printf '%s\n' '[package]' 'name = "path-probe"' 'version = "0.1.0"' 'edition = "2021"' > "$project/Cargo.toml"
printf '%s\n' 'fn main() { println!("{}", file!()); }' > "$project/src/main.rs"
target="$project/target"
export CARGO_TARGET_DIR="$target"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
xp_release_rust_paths "$target" "$project"
. "$here/release-profile.sh"
xp_release_profile "$(rustc --print host-tuple)"
cargo build --release --offline --quiet --manifest-path "$project/Cargo.toml"
check "$target/release/path-probe"
# Cargo normally passes the relative source path, so also exercise a direct
# absolute rustc input using exactly the generated encoded remap arguments.
# A deliberately unremapped build must fail the scanner.
rustc --edition 2021 -O -C debuginfo=0 -C strip=symbols "$project/src/main.rs" -o "$tmp/unmapped"
if check "$tmp/unmapped" > "$tmp/log" 2>&1; then
    printf '%s\n' 'Unmapped absolute rustc source path escaped the scanner.' >&2
    exit 1
fi
old_ifs=$IFS
IFS=$(printf '\037')
set -f
# Deliberately split only on Cargo's encoded separator, preserving spaces.
# shellcheck disable=SC2086
set -- $CARGO_ENCODED_RUSTFLAGS
set +f
IFS=$old_ifs
rustc --edition 2021 -O -C debuginfo=0 -C strip=symbols "$@" "$project/src/main.rs" -o "$tmp/mapped"
check "$tmp/mapped"
