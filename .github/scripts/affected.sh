#!/bin/bash
# Which crates can a pull request change the result of?
#
#   affected.sh [--for CRATE|all]
#
# The answer is the crates with a changed file plus every crate that depends on one of
# them (path dependencies in the workspace, read with cargo metadata), or ALL. ALL is the
# answer, and the fail-safe, whenever this is not a pull_request event, the file list or
# the graph cannot be read, or a changed file is not clearly inside one crate or on the
# short list of files no test reads (docs/, changelog/, top-level *.md, LICENSE). So a
# change to a workflow, a script, Cargo.lock, the root Cargo.toml, rust-toolchain,
# deny.toml, scripts/patches/, scripts/setup.sh, tools/ or tests/ always runs everything.
#
# Inputs (environment): EVENT_NAME, PR_NUMBER, GITHUB_REPOSITORY, GH_TOKEN, and for
# tests CHANGED_FILES_FILE (one path per line, used instead of the API).
# Output: lines "all=true|false", "crates=a b c" and, with --for, "run=true|false"
# on $GITHUB_OUTPUT (stdout when unset); the reason goes to the log.
# --for CRATE: run is true when CRATE is affected (or not a workspace package). --for all: run is true when any crate is.
set -uo pipefail
for_crate=""
[ "${1:-}" = "--for" ] && for_crate=${2:-}
out=${GITHUB_OUTPUT:-/dev/stdout}

emit() { # all crates reason
    local run=true
    if [ "$1" = false ] && [ -n "$for_crate" ]; then
        run=false
        if [ "$for_crate" = all ]; then [ -n "$2" ] && run=true
        else case " $2 " in *" $for_crate "*) run=true ;; esac; fi
    fi
    {
        echo "all=$1"
        echo "crates=$2"
        [ -n "$for_crate" ] && echo "run=$run"
    } >> "$out"
    if [ "$run" = true ] || [ -z "$for_crate" ]; then
        echo "affected: all=$1 crates=[$2]: $3"
    else
        echo "not affected: ${for_crate} has no changed crate in it or in its workspace dependencies (crates affected: [${2:-none}]); the job reports success without running"
    fi
    exit 0
}

if [ "${EVENT_NAME:-}" != pull_request ]; then
    emit true "" "event is ${EVENT_NAME:-unknown}, not pull_request: everything runs"
fi

if [ -n "${CHANGED_FILES_FILE:-}" ]; then
    files=$(cat "$CHANGED_FILES_FILE") || files=""
else
    files=$(gh api --paginate "repos/${GITHUB_REPOSITORY}/pulls/${PR_NUMBER}/files" \
        --jq '.[] | .filename, (.previous_filename // empty)') || files=""
fi
[ -n "$files" ] || emit true "" "the file list could not be read: everything runs"
[ "$(printf '%s\n' "$files" | wc -l)" -lt 2900 ] || emit true "" "3000 files or more (the API stops there): everything runs"

# name, directory (relative to the root) and path dependencies of every workspace crate.
meta=$(cargo metadata --format-version 1 --no-deps --locked 2>/dev/null) || meta=""
[ -n "$meta" ] || emit true "" "the workspace graph could not be read: everything runs"
root=$(printf '%s' "$meta" | jq -r '.workspace_root') || root=""
[ -n "$root" ] || emit true "" "the workspace graph could not be read: everything runs"
dirs=$(printf '%s' "$meta" | jq -r --arg r "$root/" \
    '.packages[] | "\(.name) \(.manifest_path | sub("/Cargo.toml$"; "") | ltrimstr($r))"') || dirs=""
edges=$(printf '%s' "$meta" | jq -r --arg r "$root/" \
    '.packages[] | .name as $n | .dependencies[] | select(.path != null) | "\($n) \(.path | ltrimstr($r))"') || edges=""
[ -n "$dirs" ] || emit true "" "the workspace graph is empty: everything runs"

# Requires bash 4+ (associative arrays).
declare -A dir2name=() hit=()
while read -r name dir; do
    [[ -n "$dir" && "$dir" != /* ]] || emit true "" "a crate at the root: everything runs"
    dir2name[$dir]=$name
done <<< "$dirs"

if [ -n "$for_crate" ] && [ "$for_crate" != all ]; then
    known=0
    for name in "${dir2name[@]}"; do
        [ "$name" = "$for_crate" ] && { known=1; break; }
    done
    [ "$known" = 1 ] || emit true "" "$for_crate is not a package of the workspace: everything runs"
fi

while IFS= read -r f; do
    [ -n "$f" ] || continue
    case "$f" in docs/*|changelog/*|LICENSE) continue ;; esac
    [[ "$f" != */* && "$f" == *.md ]] && continue
    found=""
    for d in "${!dir2name[@]}"; do
        if [[ "$f" == "$d"/* && ${#d} -gt ${#found} ]]; then found=$d; fi
    done
    [ -n "$found" ] || emit true "" "$f is not inside a crate and not on the list of files no test reads: everything runs"
    hit[${dir2name[$found]}]=1
done <<< "$files"

# Close over "depends on": a crate whose dependency is affected is affected.
changed=1
while [ "$changed" = 1 ]; do
    changed=0
    while read -r from depdir; do
        [ -n "$from" ] || continue
        dep=${dir2name[${depdir#./}]:-}
        [ -n "$dep" ] || continue
        if [ -n "${hit[$dep]:-}" ] && [ -z "${hit[$from]:-}" ]; then hit[$from]=1; changed=1; fi
    done <<< "$edges"
done
list=$(printf '%s\n' "${!hit[@]}" | sort | xargs)
emit false "$list" "changed files map to crates [$list]"
