#!/bin/bash
# The commands of the checks that can run on a GitHub machine or on one of ours (.github/workflows/lab.yml),
# written once so that both do the same.  Usage: ci-task.sh setup|run lint|test|msrv|coverage
set -euo pipefail
stable=1.100.0
msrv=1.96

toolchain() {
    local version=$1
    shift
    rustup toolchain install "$version" --profile minimal "$@" --no-self-update
    rustup default "$version"
}

case "$1 $2" in
"setup lint") toolchain "$stable" --component clippy ;;
"setup test") toolchain "$stable" ;;
"setup msrv") toolchain "$msrv" ;;
"setup coverage") toolchain "$stable" --component llvm-tools-preview ;;
"run lint")
    cargo clippy --locked --all-targets -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --document-private-items
    ;;
"run test")
    # Unit, view (ratatui test backend), key and pseudo-terminal tests, and the
    # end-to-end test that plays to the file output.
    cargo test --locked
    ;;
"run msrv") cargo check --locked --all-targets ;;
"run coverage") "$(dirname "$0")/coverage.sh" ;;
*)
    echo "unknown: $*" >&2
    exit 2
    ;;
esac
