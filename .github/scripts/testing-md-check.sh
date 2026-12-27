#!/bin/bash
# docs/testing.md and the workflow files agree: every file in .github/workflows is named in docs/testing.md,
# and docs/testing.md names no workflow that does not exist. A workflow is named by its link to the
# runs, "actions/workflows/NAME.yml". Usage: testing-md-check.sh [docs/testing.md [WORKFLOW_DIR]]
set -euo pipefail
doc=${1:-docs/testing.md}
dir=${2:-.github/workflows}

[ -f "$doc" ] || { echo "::error::$doc does not exist"; exit 1; }
[ -d "$dir" ] || { echo "::error::$dir does not exist"; exit 1; }

files=$(find "$dir" -maxdepth 1 -type f -name '*.yml' -printf '%f\n' | sort -u)
named=$(grep -o 'actions/workflows/[A-Za-z0-9_.-]*\.yml' "$doc" | sed 's|.*/||' | sort -u || true)

[ -n "$files" ] || { echo "::error::no workflow file found in $dir, nothing was checked"; exit 1; }

status=0
for f in $(comm -23 <(echo "$files") <(echo "$named")); do
    echo "::error::$dir/$f exists, but $doc does not name it (add a row with a link to actions/workflows/$f)"
    status=1
done
for f in $(comm -13 <(echo "$files") <(echo "$named")); do
    echo "::error::$doc names the workflow $f, but $dir/$f does not exist"
    status=1
done
[ "$status" = 0 ] && echo "$doc names all $(echo "$files" | wc -l) workflows, and only them."
exit "$status"
