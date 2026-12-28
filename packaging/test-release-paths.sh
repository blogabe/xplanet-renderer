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
cargo build --release --offline --quiet --manifest-path "$project/Cargo.toml"
check "$target/release/path-probe"
