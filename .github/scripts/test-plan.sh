#!/bin/bash
# Test plan rows: one file for each row, so two changes never edit the same lines of the table.
#   test-plan.sh assemble [--dir D]              print the table of all rows
#   test-plan.sh check    [--dir D] [--plan F]   fail if a row file is malformed or the plan holds a table;
#                                                in a CI job the table goes to the job summary
# The table is never committed: each change with a test would edit it, and each merge would put the
# others in conflict.
# A row is docs/test-plan.d/<area>-<slug>.md with one "key: value" line each for
#   risk, test, where, state    (state starts with exists, partial or planned; more text may follow)
# and an optional "order: <number>". Rows are sorted by order (a row without one sorts last,
# at 1000), then by file name.
set -euo pipefail
export LC_ALL=C
dir=docs/test-plan.d; plan=docs/test-plan.md
cmd=${1:?usage: test-plan.sh assemble|check}; shift
while [ $# -gt 0 ]; do
    case $1 in
        --dir) dir=${2:?}; shift 2 ;;
        --plan) plan=${2:?}; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

list() { [ -d "$dir" ] || return 0; find "$dir" -maxdepth 1 -type f -name '*.md' ! -iname 'README.md' | sort; }

field() { # file key -> value of the first "key: value" line
    local line
    line=$(grep -m1 "^$2: " "$1" || true)
    printf '%s' "${line#"$2: "}"
}

validate() { # one line for each problem; returns 1 if there is one
    local f name k v bad=0 n
    while IFS= read -r f; do
        [ -n "$f" ] || continue
        name=${f##*/}
        if ! [[ $name =~ ^[a-z0-9]+(-[a-z0-9]+)+\.md$ ]]; then
            echo "$f: the name must be <area>-<slug>.md (lower case, digits, hyphens)"; bad=1; continue
        fi
        if grep -qv -e '^[a-z]*: ' -e '^$' "$f"; then
            echo "$f: every line must be \"key: value\" (a row is one line for each cell)"; bad=1; continue
        fi
        for k in risk test where state; do
            n=$(grep -c "^$k: " "$f" || true)
            if [ "$n" != 1 ]; then echo "$f: needs exactly one \"$k: \" line (has $n)"; bad=1; continue 2; fi
            v=$(field "$f" "$k")
            if [ -z "${v//[[:space:]]/}" ]; then echo "$f: \"$k\" is empty"; bad=1; continue 2; fi
            if [[ $v == *'|'* ]]; then echo "$f: \"$k\" holds a | (it would break the table)"; bad=1; continue 2; fi
        done
        v=$(field "$f" state)
        if ! [[ $v =~ ^(exists|partial|planned)($|[^a-z]) ]]; then
            echo "$f: state must start with exists, partial or planned"; bad=1
        fi
        if grep -q '^order: ' "$f" && ! [[ $(field "$f" order) =~ ^[0-9]+$ ]]; then
            echo "$f: order must be a number"; bad=1
        fi
        if grep -qv -e '^\(risk\|test\|where\|state\|order\): ' -e '^$' "$f"; then
            echo "$f: unknown key (risk, test, where, state and order only)"; bad=1
        fi
    done < <(list)
    return $bad
}

render() { # the table, header included
    local f o
    echo '| Risk | Test | Where it runs | State |'
    echo '| --- | --- | --- | --- |'
    while IFS= read -r f; do
        [ -n "$f" ] || continue
        o=$(field "$f" order); o=$((10#${o:-1000}))
        printf '%08d\t%s\n' "$o" "$f"
    done < <(list) | sort -t$'\t' -k1,1 -k2,2 | cut -f2 | while IFS= read -r f; do
        printf '| %s | %s | %s | %s |\n' "$(field "$f" risk)" "$(field "$f" test)" "$(field "$f" where)" "$(field "$f" state)"
    done
}

no_table() { # the plan is there and holds no table line and no marker of the old generated table
    [ -f "$plan" ] || { echo "$plan is missing" >&2; return 1; }
    if grep -q -e '^[[:space:]]*|' -e '<!-- test-plan:' "$plan"; then
        echo "$plan holds a table or the markers of one: remove them, the rows are only in $dir" >&2; return 1
    fi
}

case $cmd in
    check)
        out=$(validate) || { printf '%s\n' "$out" >&2; exit 1; }
        no_table || exit 1
        if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
            { echo '## Test plan'; echo; render; } >> "$GITHUB_STEP_SUMMARY"
        fi
        echo "test plan rows: ok ($(list | grep -c . || true))" ;;
    assemble)
        out=$(validate) || { printf '%s\n' "$out" >&2; exit 1; }
        render ;;
    *) echo "unknown command: $cmd" >&2; exit 2 ;;
esac
