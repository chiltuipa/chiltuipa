#!/bin/bash
# Tests of affected.sh: every skip has a twin that must run. Run from the repository root.
set -uo pipefail
tool=$PWD/.github/scripts/affected.sh
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failures=0

# check NAME EVENT FOR WANT-RUN "files..."
check() {
    local name=$1 event=$2 for=$3 want=$4; shift 4
    printf '%s\n' "$@" > "$work/files"
    : > "$work/out"
    EVENT_NAME=$event CHANGED_FILES_FILE=$work/files GITHUB_OUTPUT=$work/out "$tool" --for "$for" > "$work/log" 2>&1
    if grep -qx "run=$want" "$work/out"; then echo "ok:   $name"
    else echo "FAIL: $name (wanted run=$want)"; cat "$work/out" "$work/log"; failures=$((failures + 1)); fi
}
check "docs only skips"                  pull_request all false docs/guide.md changelog/1-a.md README.md
check "not affected says so"             pull_request all false docs/guide.md
grep -q "not affected" "$work/log" || { echo "FAIL: log has no 'not affected'"; failures=$((failures + 1)); }
check "lower crate runs itself"          pull_request chilpa-media true crates/chilpa-media/src/lib.rs
check "lower crate runs the dependent"   pull_request chiltuipa true crates/chilpa-media/src/lib.rs
check "unrelated crate skips"            pull_request chilpa-remote false crates/chilpa-media/src/lib.rs
check "dependent change skips the lower" pull_request chilpa-media false crates/chiltuipa/src/main.rs
check "all variant runs on any crate"    pull_request all true crates/chilpa-remote/src/lib.rs
check "lock file runs everything"        pull_request chilpa-remote true Cargo.lock
check "root manifest runs everything"    pull_request chilpa-remote true Cargo.toml
check "workflow runs everything"         pull_request chilpa-remote true .github/workflows/ci.yml
check "script runs everything"           pull_request chilpa-remote true .github/scripts/affected.sh
check "patches run everything"           pull_request chilpa-remote true scripts/patches/a.patch
check "deny.toml runs everything"        pull_request chilpa-remote true deny.toml
check "scripts/setup.sh runs everything"         pull_request chilpa-remote true scripts/setup.sh
check "nested md in a crate is a crate"  pull_request chilpa-remote true crates/chilpa-remote/README.md
check "push runs everything"             push chilpa-remote true docs/guide.md
check "schedule runs everything"         schedule chilpa-remote true docs/guide.md
check "empty file list runs everything"  pull_request chilpa-remote true ""
[ "$failures" = 0 ] && echo "all passed" || { echo "$failures failed"; exit 1; }
