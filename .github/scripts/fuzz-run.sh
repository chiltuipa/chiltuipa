#!/bin/bash
# The cargo-fuzz targets in fuzz/, one after another, from the seeds in fuzz/corpus/<target>.
# Needs a nightly toolchain as the default and cargo-fuzz on the PATH.
#
#     .github/scripts/fuzz-run.sh SECONDS [TARGET...]
#
# A crash, leak or timeout fails the run; its input stays in fuzz/artifacts/<target>/ (the
# workflow uploads it). With CORPUS_DIR set, the finds of each target are kept in
# $CORPUS_DIR/<target> (the nightly run caches it between runs); the seeds in the
# repository are never written to.
set -euo pipefail

seconds=${1:-60}
shift || true
cd fuzz
if [[ $# -gt 0 ]]; then
    targets=("$@")
else
    targets=()
    while read -r t; do
        [[ -f "fuzz_targets/$t.rs" ]] && targets+=("$t")
    done < <(cargo fuzz list)
fi
[[ ${#targets[@]} -gt 0 ]] || { echo "::error::no fuzz targets"; exit 1; }
# the prebuilt cargo-fuzz is a musl build and would default to the musl target, which has no sanitizers
TARGET=--target=x86_64-unknown-linux-gnu
cargo fuzz build -O -a "$TARGET"
status=0
for t in "${targets[@]}"; do
    echo "::group::$t, $seconds s"
    work=${CORPUS_DIR:+$CORPUS_DIR/$t}
    work=${work:-$(mktemp -d)}
    mkdir -p "$work" "corpus/$t"
    cp -rn "corpus/$t/." "$work/"
    # The window's command line starts a facade with threads of its own: no leak check there.
    extra=()
    [[ $t == command_line ]] && extra+=(-detect_leaks=0)
    if cargo fuzz run -O -a "$TARGET" "$t" "$work" -- -max_total_time="$seconds" -timeout=30 -rss_limit_mb=4096 -print_final_stats=1 "${extra[@]}"; then
        echo "$t: no failures in $seconds s"
    else
        echo "::error::fuzz target $t failed (input in fuzz/artifacts/$t/)"
        status=1
    fi
    echo "::endgroup::"
done
exit $status
