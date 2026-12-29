#!/bin/bash
# Tests of drop-in.sh --check-names: a crate name collision with Chilpa fails with a clear message.
set -uo pipefail
tool=$(cd "$(dirname "$0")/.." && pwd)/drop-in.sh
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failures=0
expect() { # name want-exit want-text command...
    local name=$1 want=$2 text=$3 out got
    shift 3
    out=$("$@" 2>&1); got=$?
    if [ "$got" != "$want" ] || { [ -n "$text" ] && ! grep -qF -- "$text" <<< "$out"; }; then
        echo "FAIL: $name (exit $got, wanted $want, wanted text: $text)"
        echo "      output: $out"
        failures=$((failures + 1))
    else
        echo "ok:   $name"
    fi
}
fresh() {
    rm -rf "$work/chilpa"
    mkdir -p "$work/chilpa/crates"
    printf '[[package]]\nname = "chilpa-core"\n' > "$work/chilpa/Cargo.lock"
}
fresh; expect "no collision" 0 "" "$tool" --check-names "$work/chilpa"
fresh; mkdir -p "$work/chilpa/crates/chilpa-radio"; expect "Chilpa's own chilpa-radio does not collide" 0 "" "$tool" --check-names "$work/chilpa"
fresh; mkdir -p "$work/chilpa/crates/chilpa-chiltuipa-radio"; expect "collision in crates/" 1 "name collision: 'chilpa-chiltuipa-radio' already exists in Chilpa at crates/chilpa-chiltuipa-radio" "$tool" --check-names "$work/chilpa"
fresh; printf '[[package]]\nname = "chilpa-chiltuipa-settings"\n' >> "$work/chilpa/Cargo.lock"; expect "collision in Cargo.lock" 1 "name collision: 'chilpa-chiltuipa-settings' already exists in Chilpa's Cargo.lock" "$tool" --check-names "$work/chilpa"
expect "missing directory" 2 "is not a directory" "$tool" --check-names "$work/no-such-dir"
[ "$failures" = 0 ] && echo "drop-in-test: all ok" || { echo "drop-in-test: $failures failed"; exit 1; }
