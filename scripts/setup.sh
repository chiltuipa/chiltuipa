#!/bin/sh
# Puts the crates into a clone of Chilpa at the commit they were written for.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "${1:?a clone of Chilpa}"
git checkout --quiet 67dfb086
for p in "$here"/scripts/patches/*.patch; do
    git apply "$p"
done
cp -r "$here/crates/." crates/
# The files of Chilpa that every crate adds to, its Cargo.lock among them.
python3 "$here/scripts/patches/join.py" .
echo "ready: cargo build --release -p chiltuipa"
