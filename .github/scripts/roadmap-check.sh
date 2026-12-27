#!/bin/bash
# Keeps docs/roadmap.md in step with the code. A roadmap line is "- [ ] text (#n, ...)"; a
# ticked line "- [x] text (since 0.1.1)" is in a release.
#
#   roadmap-check.sh pr      --roadmap FILE --text FILE
#       Every issue that the text (the pull request body and its commit messages) closes with
#       "Closes #n", "Fixes #n" or "Resolves #n", and that is on a roadmap line, must have that
#       line ticked.
#   roadmap-check.sh release --roadmap FILE --issues FILE --subjects FILE [--old FILE --version V]
#       For a release: a closed issue on a roadmap line needs the line ticked; a ticked line
#       needs all its issues closed; an issue named in a "feat(...)" subject since the last release
#       needs a roadmap line; with --old (the roadmap of the last release) and --version, a line
#       ticked since then must say "since V". A ticked line may name an open issue only as "(part of [#n](link))". No line, ticked or not, may say "in review" or "next build".
#   roadmap-check.sh notes   --roadmap FILE --old FILE [--previous V]
#       Prints the lines ticked since the old roadmap, without the tick and the "since" text.
#
# Both modes also require "since <version>" on every ticked line. FILE of --issues has one line
# per issue, "NUMBER open" or "NUMBER closed" (gh issue list --state all). FILE of --subjects has
# one commit subject per line. Exit 0 when all is well; otherwise the lines that break a rule are
# printed and the exit is 1. Needs no network.
set -euo pipefail

mode=${1:?pr, release or notes}; shift
roadmap=""; text=""; issues=""; subjects=""; old=""; version=""; previous=""
while [ $# -gt 0 ]; do
    case $1 in
        --roadmap) roadmap=$2 ;; --text) text=$2 ;; --issues) issues=$2 ;;
        --subjects) subjects=$2 ;; --old) old=$2 ;; --version) version=$2 ;; --previous) previous=$2 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift 2
done
[ -f "$roadmap" ] || { echo "no roadmap file: $roadmap" >&2; exit 2; }

failed=0
bad() { echo "roadmap: $*"; failed=1; }
lines() { grep -E '^- \[[ x]\] ' "$1" || true; }                # the checklist lines
# Issue numbers written as "#n" or as bare URLs to this repository's issues.
numbers() {
    {
        grep -oE '#[0-9]+' <<< "$1" | tr -d '#'
        grep -oE 'https?://github\.com/chiltuipa/chiltuipa/issues/[0-9]+' <<< "$1" | sed 's|.*/||'
    } | sort -un || true
}
# Remove HTML comments (<!-- ... -->) and inline backtick code spans so a commented-out
# or quoted "part of" group neither excuses an open issue nor triggers a format error.
strip_nonvisible() {
    awk '{
        s = $0; out = ""
        while (length(s) > 0) {
            c = index(s, "<!--")
            b = index(s, "`")
            if (c > 0 && (b == 0 || c < b)) {
                out = out substr(s, 1, c - 1)
                rest = substr(s, c + 4)
                e = index(rest, "-->")
                if (e == 0) { s = ""; break }
                s = substr(rest, e + 3)
            } else if (b > 0) {
                out = out substr(s, 1, b - 1)
                rest = substr(s, b + 1)
                e = index(rest, "`")
                if (e == 0) { out = out substr(s, b); break }
                s = substr(rest, e + 1)
            } else {
                out = out s
                break
            }
        }
        print out
    }' <<< "$1"
}
# Last path segment of a URL (stripping ?query, #fragment, and trailing /).
url_issue_number() {
    local u=$1
    u=${u%%\#*}
    u=${u%%\?*}
    u=${u%/}
    printf '%s' "${u##*/}"
}
ticked() { [[ $1 == "- [x] "* ]]; }
plain() { sed -E 's/^- \[[ x]\] //; s/ ?\(since [^)]*\)//' <<< "$1"; }   # the line without tick and since

# A ticked line says since which version, in round brackets.
while IFS= read -r line; do
    [ -n "$line" ] || continue
    if ticked "$line" && ! grep -qE '\(since [0-9][^)]*\)' <<< "$line"; then
        bad "ticked, but no \"(since <version>)\": $line"
    fi
done <<< "$(lines "$roadmap")"

state_of() { awk -v n="$1" '$1 == n { print $2 }' "$issues"; }

case $mode in
pr)
    [ -f "$text" ] || { echo "no text file: $text" >&2; exit 2; }
    # "Closes #n" and the other keywords GitHub knows, in any case, also "Closes: #n".
    closed=$(grep -ioE '(^|[^[:alnum:]])(close[sd]?|fix(e[sd])?|resolve[sd]?):? +#[0-9]+' "$text" | grep -oE '[0-9]+$' | sort -un || true)
    # A line with several issues is ticked with the last of them: it must be ticked in this change
    # when every issue on it is closed by this change or (with --issues) was closed before.
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        ticked "$line" && continue
        open=""; hit=""
        for n in $(numbers "$line"); do
            if grep -qxF "$n" <<< "$closed"; then hit=$n
            elif [ -n "$issues" ] && [ -f "$issues" ] && [ -n "$(state_of "$n")" ]; then
                [ "$(state_of "$n")" = closed ] || open="$open $n"
            elif [ -z "$issues" ]; then open="$open $n"
            fi
        done
        [ -n "$hit" ] && [ -z "$open" ] && bad "this change closes #$hit, so its roadmap line must be ticked in the same change: $line"
    done <<< "$(lines "$roadmap")"
    ;;
release)
    [ -f "$issues" ] && [ -f "$subjects" ] || { echo "release needs --issues and --subjects" >&2; exit 2; }
    all=""
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        nclosed=0; nopen=0
        # "(part of [#n](link))" on a ticked line: this line is a part of issue n, which may stay open.
        # Ignore HTML comments and inline code spans so a commented or quoted group never counts.
        visible=$(strip_nonvisible "$line")
        part_groups=$(grep -oiE '\(part of \[#[0-9]+\]\(https?://[^] ()[]*\)(, \[#[0-9]+\]\(https?://[^] ()[]*\))*[,)]' <<< "$visible" || true)
        parts=""
        if [ -n "$part_groups" ]; then
            while IFS= read -r link; do
                [ -n "$link" ] || continue
                lnum=$(sed -E 's/^\[#([0-9]+)\]\((.*)\)$/\1/' <<< "$link")
                lurl=$(sed -E 's/^\[#([0-9]+)\]\((.*)\)$/\2/' <<< "$link")
                tnum=$(url_issue_number "$lurl")
                if [ "$tnum" != "$lnum" ]; then
                    ticked "$line" && bad "link target does not match #$lnum: $line"
                else
                    parts+="${parts:+$'\n'}$lnum"
                fi
            done < <(grep -oE '\[#[0-9]+\]\(https?://[^] ()[]*\)' <<< "$part_groups" || true)
        fi
        if ticked "$line" && grep -qiE 'part of' <<< "$visible" && [ "$(grep -oiE '\(part of \[#[0-9]+\]\(https?://[^] ()[]*\)(, \[#[0-9]+\]\(https?://[^] ()[]*\))*[,)]' <<< "$visible" | wc -l)" -ne "$(grep -oiE 'part of' <<< "$visible" | wc -l)" ]; then bad "\"part of\" must be written \"(part of [#n](link))\": $line"; fi
        for n in $(numbers "$line"); do
            all="$all $n"
            s=$(state_of "$n")
            [ -n "$s" ] || continue                       # not an issue (a label link, a pull request)
            if [ "$s" = closed ]; then nclosed=$((nclosed + 1)); else nopen=$((nopen + 1)); fi
            if ticked "$line" && [ "$s" != closed ] && ! grep -qxF "$n" <<< "$parts"; then bad "ticked, but #$n is $s (a part of an open issue is written \"(part of [#$n](link))\"): $line"; fi
        done
        # A line with several issues is ticked when the last one is closed, not before.
        if ! ticked "$line" && [ $nclosed -gt 0 ] && [ $nopen -eq 0 ]; then bad "every issue on the line is closed, so the line must be ticked: $line"; fi
    done <<< "$(lines "$roadmap")"
    # A release leaves no line that says it is still waiting: "in review" or "next build" is a
    # state between a merge and a release, and the release ends it.
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        if grep -qiE 'in[[:space:]]+review|next[[:space:]]+build' <<< "$line"; then bad "waits for a release that is made: $line"; fi
    done <<< "$(lines "$roadmap")"
    # A feature merged since the last release needs a line. Only numbers that are issues count:
    # a squash merge names its pull request in the subject.
    while IFS= read -r subject; do
        [[ $subject == feat* ]] || continue
        for n in $(numbers "$subject"); do
            [ -n "$(state_of "$n")" ] || continue
            case " $all " in *" $n "*) ;; *) bad "merged feature of #$n has no roadmap line: $subject" ;; esac
        done
    done < "$subjects"
    if [ -n "$old" ]; then
        : "${version:?--old needs --version}"
        while IFS= read -r line; do
            ticked "$line" || continue
            grep -qF -- "$(plain "$line")" <(lines "$old" | grep '^- \[x\] ' | sed -E 's/^- \[x\] //; s/ ?\(since [^)]*\)//') && continue
            # A line ticked after the last tag for something that was already in that release
            # (a late correction of the roadmap) says that release, and is not new: --previous.
            [ -z "$previous" ] || ! grep -qF "(since $previous)" <<< "$line" || continue
            grep -qF "(since $version)" <<< "$line" || bad "ticked since the last release, so it must say \"(since $version)\": $line"
        done <<< "$(lines "$roadmap")"
    fi
    ;;
notes)
    [ -f "$old" ] || { echo "notes needs --old" >&2; exit 2; }
    oldticked=$(lines "$old" | grep '^- \[x\] ' | sed -E 's/^- \[x\] //; s/ ?\(since [^)]*\)//' || true)
    while IFS= read -r line; do
        ticked "$line" || continue
        p=$(plain "$line")
        grep -qxF -- "$p" <<< "$oldticked" && continue
        [ -z "$previous" ] || ! grep -qF "(since $previous)" <<< "$line" || continue
        echo "$p"
    done <<< "$(lines "$roadmap")"
    exit 0
    ;;
*) echo "unknown mode $mode" >&2; exit 2 ;;
esac

[ $failed = 0 ] && echo "roadmap: ok"
exit $failed
