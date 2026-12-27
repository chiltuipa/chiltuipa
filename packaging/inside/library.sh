#!/bin/sh
# In the builder: the synthetic library the proof plays from.
set -eu
cd /src
# The same flags as rpm.sh: cargo keeps one build of a crate per flags, so the rpm build reuses this one.
export RUSTFLAGS="--remap-path-prefix=/src=. --remap-path-prefix=/cargo=/cargo"
cargo build --release --locked -p chiltuipa --example library -j "$JOBS"
rm -rf /out/library; mkdir -p /out/library
/target/release/examples/library /out/library/music
