#!/bin/bash
# Tests of roadmap-check.sh on the saved files in tests/roadmap.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check=$here/../roadmap-check.sh
f=$here/roadmap
failures=0

expect() { # name want-exit want-text-in-output command...
    name=$1; want=$2; text=$3; shift 3
    out=$("$@" 2>&1); got=$?
    if [ "$got" != "$want" ] || { [ -n "$text" ] && ! grep -qF -- "$text" <<< "$out"; }; then
        echo "FAIL: $name (exit $got, wanted $want, wanted text: $text)"; printf "    %s\n" "${out//$'\n'/$'\n    '}"
        failures=$((failures + 1))
    else
        echo "ok:   $name"
    fi
}

rel() { "$check" release --roadmap "$f/$1" --issues "$f/${ISSUES:-issues.txt}" --subjects "$f/$2" "${@:3}"; }
pr() { "$check" pr --roadmap "$f/$1" --text "$f/$2"; }
pr2() { "$check" pr --roadmap "$f/$1" --text "$f/$2" --issues "$f/$3"; }

expect "release: all in step" 0 "roadmap: ok" rel roadmap-good.md subjects-ok.txt
expect "release: closed issue on an unticked line" 1 "every issue on the line is closed, so the line must be ticked" rel roadmap-unticked.md subjects-ok.txt
expect "release: ticked line with an open issue" 1 "ticked, but #1 is open" rel roadmap-ticked-open.md subjects-ok.txt
expect "release: a line that says in review is refused" 1 "waits for a release that is made" rel roadmap-waiting.md subjects-ok.txt
expect "release: the same line without the waiting words passes" 0 "roadmap: ok" rel roadmap-waiting-fixed.md subjects-ok.txt
expect "release: part of an open issue on a ticked line passes" 0 "roadmap: ok" rel roadmap-partof-open.md subjects-ok.txt
expect "release: part of two open issues passes" 0 "roadmap: ok" rel roadmap-partof-many.md subjects-ok.txt
expect "release: a plain open issue after a part of fails" 1 "ticked, but #47 is open" rel roadmap-partof-plain-after.md subjects-ok.txt
expect "release: a plain open issue before a part of fails" 1 "ticked, but #47 is open" rel roadmap-partof-plain-before.md subjects-ok.txt
expect "release: an issue number in the link address is not an issue" 1 "ticked, but #47 is open" rel roadmap-partof-fragment.md subjects-ok.txt
expect "release: a bracketed number in the link address fails" 1 "must be written" rel roadmap-partof-bracket.md subjects-ok.txt
expect "release: Part of with a capital passes" 0 "roadmap: ok" rel roadmap-partof-capital.md subjects-ok.txt
expect "release: part  of with two spaces fails" 1 "ticked, but #1 is open" rel roadmap-partof-spacing.md subjects-ok.txt
expect "release: the same line without part of fails" 1 "ticked, but #1 is open" rel roadmap-partof-missing.md subjects-ok.txt
expect "release: part of a closed issue passes" 0 "roadmap: ok" rel roadmap-partof-closed.md subjects-ok.txt
expect "release: a malformed part of fails" 1 "must be written" rel roadmap-partof-bad.md subjects-ok.txt
expect "release: part of inside HTML comment does not excuse open issue" 1 "ticked, but #1 is open" rel roadmap-partof-comment.md subjects-ok.txt
expect "release: part of inside code span does not excuse open issue" 1 "ticked, but #1 is open" rel roadmap-partof-code.md subjects-ok.txt
expect "release: part of inside comment with no open issue passes" 0 "roadmap: ok" rel roadmap-partof-comment-ignored.md subjects-ok.txt
expect "release: link target mismatch in part of fails" 1 "link target does not match #1" rel roadmap-partof-mismatch.md subjects-ok.txt
expect "release: bare open issue URL on ticked line fails" 1 "ticked, but #47 is open" rel roadmap-partof-bare-url.md subjects-ok.txt
expect "release: bare issue URL of another repo is ignored" 0 "roadmap: ok" rel roadmap-partof-other-repo-url.md subjects-ok.txt
expect "release: an open line that says in review fails" 1 "waits for a release that is made" rel roadmap-open-review.md subjects-ok.txt
expect "release: its twin without the words passes" 0 "roadmap: ok" rel roadmap-open-fixed.md subjects-ok.txt
expect "release: ticked line without since" 1 'no "(since <version>)"' rel roadmap-no-since.md subjects-ok.txt
expect "release: merged feature without a line" 1 "merged feature of #50 has no roadmap line" rel roadmap-good.md subjects-missing.txt
expect "release: a pull request number in a subject is not an issue" 0 "roadmap: ok" rel roadmap-good.md subjects-ok.txt
ISSUES=issues-47closed.txt expect "release: newly ticked line says the wrong version" 1 'must say "(since 0.3.0)"' \
    rel roadmap-newly-ticked.md subjects-ok.txt --old "$f/roadmap-good.md" --version 0.3.0
ISSUES=issues-47closed.txt expect "release: newly ticked line with the right version" 0 "roadmap: ok" \
    rel roadmap-newly-ticked.md subjects-ok.txt --old "$f/roadmap-good.md" --version 0.2.0
ISSUES=issues-47closed.txt expect "release: a line ticked late for the last release may say that release (--previous)" 0 "roadmap: ok" \
    rel roadmap-newly-ticked.md subjects-ok.txt --old "$f/roadmap-good.md" --version 0.3.0 --previous 0.2.0
ISSUES=issues-47closed.txt expect "release: --previous does not excuse another version" 1 'must say "(since 0.3.0)"' \
    rel roadmap-newly-ticked.md subjects-ok.txt --old "$f/roadmap-good.md" --version 0.3.0 --previous 0.1.9
expect "pr: closes an issue whose line is unticked" 1 "closes #1, so its roadmap line must be ticked" pr roadmap-good.md text-closes.txt
expect "pr: closes an issue whose line is ticked" 0 "roadmap: ok" pr roadmap-ticked-open.md text-closes.txt
expect "pr: closes an issue that is not on the roadmap" 0 "roadmap: ok" pr roadmap-good.md text-other.txt
expect "pr: mentions an issue without closing it" 0 "roadmap: ok" pr roadmap-good.md text-none.txt
expect "pr: ticked line without since" 1 'no "(since <version>)"' pr roadmap-no-since.md text-none.txt
ISSUES=issues-multi-partial.txt expect "release: a line of two issues, one still open, may stay unticked" 0 "roadmap: ok" rel roadmap-multi.md subjects-ok.txt
ISSUES=issues-multi-done.txt expect "release: a line of two issues, both closed, must be ticked" 1 "every issue on the line is closed" rel roadmap-multi.md subjects-ok.txt
expect "pr: closes one of two issues on a line, the other not known" 0 "roadmap: ok" pr roadmap-multi.md text-closes-10.txt
expect "pr: closes one of two issues, the other still open" 0 "roadmap: ok" pr2 roadmap-multi.md text-closes-11.txt issues-multi-open.txt
expect "pr: closes the last of two issues, the line must be ticked" 1 "closes #10, so its roadmap line must be ticked" pr2 roadmap-multi.md text-closes-10.txt issues-multi-done.txt
expect "pr: a keyword inside a word does not close" 0 "roadmap: ok" pr roadmap-good.md text-prefix.txt

notes=$("$check" notes --roadmap "$f/roadmap-newly-ticked.md" --old "$f/roadmap-good.md")
if [ "$notes" = "Sonos ([#47](https://example.invalid/47))" ]; then
    echo "ok:   notes: only the newly ticked line"
else
    echo "FAIL: notes: got: $notes"; failures=$((failures + 1))
fi
notes=$("$check" notes --roadmap "$f/roadmap-newly-ticked.md" --old "$f/roadmap-good.md" --previous 0.2.0)
if [ -z "$notes" ]; then
    echo "ok:   notes: a late tick for the last release is not new"
else
    echo "FAIL: notes with --previous: got: $notes"; failures=$((failures + 1))
fi
notes=$("$check" notes --roadmap "$f/roadmap-good.md" --old "$f/roadmap-good.md")
if [ -z "$notes" ]; then
    echo "ok:   notes: nothing new"
else
    echo "FAIL: notes: expected nothing, got: $notes"; failures=$((failures + 1))
fi

if [ $failures = 0 ]; then echo "roadmap-check: all tests passed"; else echo "roadmap-check: $failures failed"; exit 1; fi
