#!/bin/bash
# Test of testing-md-check.sh on small examples: it must pass when docs/testing.md and the workflow
# files agree, and fail when a workflow is not named, when a name has no file, and when there is
# nothing to check.
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
check=$here/testing-md-check.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0

# case NAME EXPECTED(0|1) DOC_TEXT FILES...
case_() {
    local name=$1 want=$2 text=$3
    shift 3
    rm -rf "$tmp/w" "$tmp/doc.md"
    mkdir "$tmp/w"
    for f in "$@"; do : > "$tmp/w/$f"; done
    printf '%s\n' "$text" > "$tmp/doc.md"
    bash "$check" "$tmp/doc.md" "$tmp/w" > "$tmp/out" 2>&1
    got=$?
    if [ "$got" = "$want" ]; then echo "ok:   $name"; else echo "FAIL: $name (exit $got, wanted $want)"; sed 's/^/      /' "$tmp/out"; fail=1; fi
}
has() { grep -q "$2" "$tmp/out" || { echo "FAIL: $1 (message lacks '$2')"; sed 's/^/      /' "$tmp/out"; fail=1; }; }

doc_ab='| [a](https://github.com/o/r/actions/workflows/a.yml) | [b](https://github.com/o/r/actions/workflows/b.yml) |'
case_ "both named" 0 "$doc_ab" a.yml b.yml
case_ "a workflow is not named" 1 "$doc_ab" a.yml b.yml c.yml
has "a workflow is not named" "c.yml exists"
case_ "a name without a file" 1 "$doc_ab" a.yml
has "a name without a file" "b.yml does not exist"
case_ "both faults at once" 1 "$doc_ab" a.yml c.yml
has "both faults at once" "c.yml exists"
has "both faults at once" "b.yml does not exist"
case_ "a bare file name in the text is not a naming" 1 'only a.yml is mentioned' a.yml
case_ "no workflow files at all" 1 "$doc_ab"
case_ "a name twice is fine" 0 "$doc_ab $doc_ab" a.yml b.yml

bash "$check" "$tmp/missing.md" "$tmp/w" > "$tmp/out" 2>&1 && { echo "FAIL: missing docs/testing.md passed"; fail=1; } || echo "ok:   missing docs/testing.md"

# The real files of this repository agree, as the job runs it.
if [ -f "$here/../../docs/testing.md" ]; then
    (cd "$here/../.." && bash "$check") > "$tmp/out" 2>&1 && echo "ok:   this repository" || { echo "FAIL: this repository"; cat "$tmp/out"; fail=1; }
fi
exit "$fail"
