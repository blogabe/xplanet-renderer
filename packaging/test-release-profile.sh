#!/bin/sh
# Portable packages are cross-built, so the profile must follow the target and
# not the build machine. Run the real recipe with a stand-in for Cargo.
set -eu
here=$(CDPATH='' cd -- "$(dirname "$0")" && pwd -P)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/xp-release-profile.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
. "$here/release-profile.sh"

for target in x86_64-apple-darwin aarch64-apple-darwin; do
    (xp_release_profile "$target"
     [ "$CARGO_PROFILE_RELEASE_LTO $CARGO_PROFILE_RELEASE_CODEGEN_UNITS $CARGO_PROFILE_RELEASE_STRIP" = 'off 1 symbols' ])
done
for target in '' unknown; do
    if (xp_release_profile "$target") 2>/dev/null; then
        printf '%s\n' "Release profile accepted the target '$target'." >&2
        exit 1
    fi
done

mkdir "$tmp/bin" "$tmp/native"
: > "$tmp/native/libcspice.a"
printf 'library\n' > "$tmp/native/libunwind.a"
printf '%s\n' '#!/bin/sh' 'echo "$XP_TEST_HOST"' > "$tmp/bin/uname"
cat > "$tmp/bin/cargo" <<'EOF'
#!/bin/sh
[ "$1 $2" = 'build --target' ] || exit 2
printf '%s\n' "$CARGO_PROFILE_RELEASE_LTO $CARGO_PROFILE_RELEASE_CODEGEN_UNITS $CARGO_PROFILE_RELEASE_STRIP" > "$XP_TEST_LOG"
mkdir -p "$CARGO_TARGET_DIR/$3/release"
for name in xplanet xplanet.exe; do printf 'program\n' > "$CARGO_TARGET_DIR/$3/release/$name"; done
EOF
chmod +x "$tmp/bin/uname" "$tmp/bin/cargo"
for host in Darwin Linux; do
    for target in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu \
        x86_64-pc-windows-gnu aarch64-pc-windows-gnullvm; do
        rm -f "$tmp/log"
        (cd "$here/.." && PATH="$tmp/bin:$PATH" XP_TEST_HOST=$host XP_TEST_LOG="$tmp/log" \
            CARGO_TARGET_DIR="$tmp/target" CSPICE_LIB_DIR="$tmp/native" \
            XP_RELEASE_ARM64_UNWIND_DIR="$tmp/native" \
            sh packaging/build-portable-renderer.sh "$target")
        if [ "$(cat "$tmp/log")" != 'fat 1 symbols' ]; then
            printf '%s\n' "Wrong release profile for $target built on $host: $(cat "$tmp/log")" >&2
            exit 1
        fi
    done
done
