#!/bin/bash
# Changelog fragments: one file for each change, so two changes never edit the same lines.
#   changelog.sh check    [--dir D]
#   changelog.sh notes    [--dir D]                      the unreleased entries, grouped by type
#   changelog.sh assemble VERSION DATE [--dir D] [--changelog F]
#   changelog.sh pr --files LIST --text TEXT [--dir D] [--advisory]
# A fragment is changelog/<number>-<slug>.md: the first line is "type: Added|Changed|Fixed|
# Removed|Security", the other lines are the text of one entry (one paragraph, no blank line).
# assemble moves the fragments under a new "## [VERSION] - DATE" heading of CHANGELOG.md, grouped
# by type in the order of TYPES below and by file name inside a group, then deletes them.
set -euo pipefail
export LC_ALL=C
TYPES="Added Changed Fixed Removed Security"
dir=changelog; changelog=CHANGELOG.md; files=""; text=""; advisory=0
cmd=${1:?usage: changelog.sh check|notes|assemble|pr}; shift
pos=()
while [ $# -gt 0 ]; do
    case $1 in
        --dir) dir=${2:?}; shift 2 ;;
        --changelog) changelog=${2:?}; shift 2 ;;
        --files) files=${2:?}; shift 2 ;;
        --text) text=${2:?}; shift 2 ;;
        --advisory) advisory=1; shift ;;
        *) pos+=("$1"); shift ;;
    esac
done

safe_name() { # replace control chars, newlines and unusual chars so logs cannot forge workflow commands
    printf '%s' "$1" | tr -c 'A-Za-z0-9._/-' '?'
}

list() { # fragment paths, NUL-delimited, in a stable order
    [ -d "$dir" ] || return 0
    find "$dir" -maxdepth 1 -type f -name '*.md' ! -iname 'README.md' -print0 | sort -z -V
}

list_all() { # every entry in $dir except README.md, NUL-delimited, in a stable order
    [ -d "$dir" ] || return 0
    find "$dir" -maxdepth 1 -mindepth 1 ! -iname 'README.md' -print0 | sort -z -V
}

list_count() {
    local n
    n=$(list | tr -cd '\0' | wc -c)
    printf '%s' "${n##* }"
}

validate() { # prints one line for each problem; returns 1 if there is one
    local f name shown first body bad=0 n
    while IFS= read -r -d '' f; do
        [ -n "$f" ] || continue
        name=${f##*/}
        shown=$(safe_name "$f")
        if [ -L "$f" ]; then
            echo "$shown: symbolic link is not allowed (must be a regular file)"; bad=1; continue
        fi
        if [ ! -f "$f" ] || [[ $name != *.md ]]; then
            echo "$shown: not a .md fragment (must be <number>-<slug>.md)"; bad=1; continue
        fi
        if ! [[ $name =~ ^[0-9]+-[a-z0-9][a-z0-9-]*\.md$ ]]; then
            echo "$shown: the name must be <number>-<slug>.md (lower case, digits, hyphens)"; bad=1; continue
        fi
        first=$(head -n 1 -- "$f")
        if ! [[ $first =~ ^type:\ (Added|Changed|Fixed|Removed|Security)$ ]]; then
            echo "$shown: the first line must be \"type: \" and one of: $TYPES"; bad=1; continue
        fi
        body=$(tail -n +2 -- "$f")
        if [ -z "${body//[[:space:]]/}" ]; then echo "$shown: no text after the type line"; bad=1; continue; fi
        n=$(printf '%s\n' "$body" | sed -e :a -e '/^[[:space:]]*$/{$d;N;ba' -e '}' | grep -c '^[[:space:]]*$' || true)
        if [ "$n" != 0 ]; then echo "$shown: a blank line inside the text (one entry is one paragraph)"; bad=1; fi
    done < <(list_all)
    return $bad
}

render() { # the grouped entries as Markdown, nothing if there are no fragments
    local t f first=1
    for t in $TYPES; do
        local hit=0
        while IFS= read -r -d '' f; do
            [ -n "$f" ] || continue
            [ "$(head -n 1 -- "$f")" = "type: $t" ] || continue
            if [ $hit = 0 ]; then
                [ $first = 1 ] || echo
                printf '### %s\n\n' "$t"; hit=1; first=0
            fi
            tail -n +2 -- "$f" | sed -e :a -e '/^[[:space:]]*$/{$d;N;ba' -e '}' \
                | awk 'NR==1 { print "- " $0; next } { sub(/^[[:space:]]+/, ""); print "  " $0 }'
        done < <(list)
    done
}

case $cmd in
    check)
        if out=$(validate); then n=$(list_count); echo "changelog fragments: ok ($n)"
        else printf '%s\n' "$out" >&2; exit 1; fi ;;
    notes)
        out=$(validate) || { printf '%s\n' "$out" >&2; exit 1; }
        render ;;
    assemble)
        version=${pos[0]:?version}; date=${pos[1]:?date}
        [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]] || { echo "version must look like 0.1.177: $version" >&2; exit 1; }
        [[ $date =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]] || { echo "date must be YYYY-MM-DD: $date" >&2; exit 1; }
        out=$(validate) || { printf '%s\n' "$out" >&2; exit 1; }
        n=$(list_count)
        [ "$n" -gt 0 ] || { echo "no fragments, $changelog unchanged"; exit 0; }
        grep -q '^## \[Unreleased\]$' "$changelog" || { echo "$changelog has no \"## [Unreleased]\" heading" >&2; exit 1; }
        # Lines left under Unreleased would end up in no release: stop and say so.
        left=$(awk '/^## \[Unreleased\]$/ {u=1; next} /^## / {u=0} u && NF' "$changelog")
        [ -z "$left" ] || { echo "$changelog still has entries under [Unreleased]; move each into a fragment first" >&2; exit 1; }
        tmp=$(mktemp); notes=$(mktemp)
        trap 'rm -f -- "${tmp:-}" "${notes:-}"' EXIT
        # Preserve the existing permissions of $changelog (mktemp creates 0600).
        cp -p -- "$changelog" "$tmp"
        render > "$notes"
        awk -v v="$version" -v d="$date" -v notes="$notes" '
            /^## \[Unreleased\]$/ { print; print ""; print "## [" v "] - " d; print "";
                while ((getline line < notes) > 0) print line; print ""; seen=1; skipblank=1; next }
            skipblank && NF == 0 { next }
            { skipblank=0; print }' "$changelog" > "$tmp"
        mv -- "$tmp" "$changelog"; tmp=""
        while IFS= read -r -d '' f; do rm -f -- "$f"; done < <(list)
        echo "assembled $n fragments under $version" ;;
    pr)
        : "${files:?--files}" "${text:?--text}"
        # User-visible code: the source of the program and of its crates.
        if ! grep -Eq '^crates/(chilpa-[^/]+|chiltuipa)/src/' "$files"; then echo "changelog: no user-visible code touched"; exit 0; fi
        if grep -Eq "^$dir/[0-9]+-[a-z0-9-]+\.md\$" "$files"; then echo "changelog: a fragment is in the change"; exit 0; fi
        if grep -qi 'no changelog' "$text"; then echo "changelog: the change says \"no changelog\""; exit 0; fi
        msg="source code changed, but no $dir/<number>-<slug>.md fragment is added; add one, or write \"no changelog\" in the title or body"
        if [ $advisory = 1 ]; then echo "::warning title=changelog::$msg"; exit 0; fi
        echo "$msg" >&2; exit 1 ;;
    *) echo "unknown command: $cmd" >&2; exit 2 ;;
esac
