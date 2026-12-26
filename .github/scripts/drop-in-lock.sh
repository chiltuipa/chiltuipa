#!/bin/bash
# scripts/patches/0002-lock.patch is generated: Chilpa's Cargo.lock at the pin plus the packages
# our crates add, nothing upgraded. Hand edits and stale hunks are what this replaces.
#
#   drop-in-lock.sh --write [CLONE]   regenerate scripts/patches/0002-lock.patch
#   drop-in-lock.sh --check [CLONE]   apply the committed patches, `cargo metadata --locked`; fails when stale
#
# CLONE is an existing clone of Chilpa (left untouched; copied); without it Chilpa is
# cloned from CHILPA_URL (default https://github.com/vicrodh/chilpa).
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
mode=${1:-}
case "$mode" in --write|--check) ;; *) echo "usage: $0 --write|--check [CLONE]" >&2; exit 2 ;; esac
out="$repo/scripts/patches/0002-lock.patch"

work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/drop-in-lock.XXXXXX")
trap 'rm -rf "$work"' EXIT
src=${2:-${CHILPA_URL:-https://github.com/vicrodh/chilpa}}
git clone --quiet -- "$src" "$work/chilpa"

# scripts/setup.sh does the rest: checks out the pin, applies the patches, copies our crates.
if [ "$mode" = --check ]; then
    # Deterministic: the committed lock must be complete as it is; nothing floats.
    sh "$repo/scripts/setup.sh" "$work/chilpa" >/dev/null
    cd "$work/chilpa"
    if cargo metadata --locked --format-version 1 >/dev/null 2>"$work/err"; then
        echo "drop-in-lock: scripts/patches/0002-lock.patch is current"; exit 0
    fi
    head -5 "$work/err" >&2
    echo "scripts/patches/0002-lock.patch is out of date: run .github/scripts/drop-in-lock.sh --write" >&2
    exit 1
fi
SETUP_SKIP_LOCK=1 sh "$repo/scripts/setup.sh" "$work/chilpa" >/dev/null
cd "$work/chilpa"
# Not --locked: Chilpa's pins stay, only our packages are added.
cargo metadata --format-version 1 >/dev/null
git diff --no-ext-diff -- Cargo.lock > "$work/new.patch"
test -s "$work/new.patch" || { echo "drop-in-lock: our crates add nothing to Cargo.lock?" >&2; exit 1; }
cp "$work/new.patch" "$out"
echo "drop-in-lock: wrote scripts/patches/0002-lock.patch"
