#!/bin/bash
# The Cargo.lock of Chilpa's tree with our crates in it is made by scripts/setup.sh (scripts/patches/join.py) and not
# committed: Chilpa's lock at the pin plus the packages our crates add, in the versions of our own Cargo.lock.
#
#   drop-in-lock.sh --check [CLONE]   make it, and fail unless cargo takes it as it is and no version in it is a new one
#
# CLONE is an existing clone of Chilpa (left untouched; copied); without it Chilpa is
# cloned from CHILPA_URL (default https://github.com/vicrodh/chilpa).
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
case "${1:-}" in
    --check) ;;
    --write) echo "drop-in-lock: nothing to write, scripts/setup.sh makes the lock of Chilpa's tree" >&2; exit 2 ;;
    *) echo "usage: $0 --check [CLONE]" >&2; exit 2 ;;
esac

work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/drop-in-lock.XXXXXX")
trap 'rm -rf "$work"' EXIT
src=${2:-${CHILPA_URL:-https://github.com/vicrodh/chilpa}}
git clone --quiet -- "$src" "$work/chilpa"

# scripts/setup.sh does the rest: checks out the pin, applies the patches, copies our crates, joins the shared files.
sh "$repo/scripts/setup.sh" "$work/chilpa" >/dev/null

# Every package is one of Chilpa's lock or of ours, in that version and with that checksum.
packages() { awk '/^\[\[package\]\]/ { if (p) print p; p = "" } /^(name|version|checksum) = / { p = p " " $3 } END { if (p) print p }' | sort -u; }
git -C "$work/chilpa" show HEAD:Cargo.lock | packages > "$work/chilpas"
packages < "$repo/Cargo.lock" > "$work/ours"
packages < "$work/chilpa/Cargo.lock" > "$work/joined"
test -s "$work/joined"
new=$(comm -23 "$work/joined" <(sort -u "$work/chilpas" "$work/ours"))
gone=$(comm -23 "$work/chilpas" "$work/joined")
if [ -n "$new$gone" ]; then
    echo "drop-in-lock: in neither lock, or lost from Chilpa's:"$'\n'"$new"$'\n'"$gone" >&2
    exit 1
fi

# Deterministic: the lock must be complete as it is; nothing floats.
cd "$work/chilpa"
if cargo metadata --locked --format-version 1 >/dev/null 2>"$work/err"; then
    echo "drop-in-lock: Chilpa's lock with our packages is complete ($(comm -23 "$work/joined" "$work/chilpas" | wc -l) added)"
    exit 0
fi
tail -n 20 "$work/err" >&2
echo "drop-in-lock: the lock that scripts/patches/join.py makes does not fit our crates. Is Cargo.lock current (cargo metadata --locked)? If it is, a crate of ours needs a newer version of a package than Chilpa locks." >&2
exit 1
