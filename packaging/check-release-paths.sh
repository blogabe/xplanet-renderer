#!/bin/sh
# Run on finished binaries (including helpers), or an extracted release tree.
set -eu
[ "$#" -gt 0 ] || { printf '%s\n' 'Usage: check-release-paths.sh FILE ...' >&2; exit 2; }
# Count matches silently so a failure never prints the embedded private path.
# Avoid grep -q: a short circuit could hide a later read error.
xp_check() {
    xp_pattern=$1
    shift
    if LC_ALL=C grep -a "$@" -- "$xp_pattern" "$xp_file" >/dev/null; then
        printf 'Build path found in %s\n' "${xp_file##*/}" >&2
        exit 1
    else
        [ "$?" -eq 1 ] || exit 2
    fi
}
for xp_file do
    [ -f "$xp_file" ] && [ -r "$xp_file" ] || {
        printf 'Missing or unreadable release file: %s\n' "${xp_file##*/}" >&2
        exit 2
    }
    xp_check '(/Users/[^/[:space:]]+/|/home/[^/[:space:]]+/|(/private)?/var/folders/|(/private)?/tmp/|[A-Za-z]:[/\\][Uu]sers[/\\][^/\\[:space:]]+[/\\])' -E
    for xp_root in "${XP_RELEASE_SCAN_ROOT:-}" "${HOME:-}" "${CARGO_HOME:-}" "${CARGO_TARGET_DIR:-}" "${CSPICE_LIB_DIR:-}" "${TMPDIR:-}"; do
        case "$xp_root" in
            /*/*) xp_check "${xp_root%/}/" -F ;;
        esac
        if [ -n "$xp_root" ] && [ -d "$xp_root" ]; then
            xp_real=$(CDPATH='' cd -- "$xp_root" && pwd -P)
            case "$xp_real" in
                /*/*) xp_check "$xp_real/" -F ;;
            esac
        fi
    done
done
