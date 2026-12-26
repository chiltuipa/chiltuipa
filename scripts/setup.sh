#!/bin/sh
# Puts the crate into a clone of Chilpa at the commit it was written for.
# SETUP_SKIP_LOCK=1 leaves out scripts/patches/0002-lock.patch (the generator of it uses that).
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "${1:?a clone of Chilpa}"
git checkout --quiet 67dfb086
for p in "$here"/scripts/patches/*.patch; do
    [ "${SETUP_SKIP_LOCK:-0}" = 1 ] && [ "${p##*/}" = 0002-lock.patch ] && continue
    git apply "$p"
done
cp -r "$here/crates/." crates/
echo "ready: cargo build --release -p chiltuipa"
