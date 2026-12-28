#!/bin/bash
# Tests of changelog.sh: every planted fault has a passing twin.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tool=$here/../changelog.sh
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failures=0

expect() { # name want-exit want-text command...
    local name=$1 want=$2 text=$3 out got
    shift 3
    out=$("$@" 2>&1); got=$?
    if [ "$got" != "$want" ] || { [ -n "$text" ] && ! grep -qF -- "$text" <<< "$out"; }; then
        echo "FAIL: $name (exit $got, wanted $want, wanted text: $text)"; printf '    %s\n' "${out//$'\n'/$'\n    '}"
        failures=$((failures + 1))
    else
        echo "ok:   $name"
    fi
}

fresh() { # a new folder with a CHANGELOG.md and an empty changelog/
    rm -rf "$work/t"; mkdir -p "$work/t/changelog"
    printf '# Changelog\n\n## [Unreleased]\n\n## 0.1.0 (demo)\n\n### Added\n\n- first\n' > "$work/t/CHANGELOG.md"
    cd "$work/t" || exit 1
}
frag() { printf 'type: %s\n%s\n' "$2" "$3" > "changelog/$1.md"; }

fresh; frag 5-good Added "A line."
expect "check: a good fragment" 0 "ok (1)" "$tool" check
fresh; frag 5-bad Improved "A line."
expect "check: an unknown type fails" 1 "must be \"type: \"" "$tool" check
fresh; frag 5-good Added "A line."; frag 6-also Fixed "Another."
expect "check: two good fragments" 0 "ok (2)" "$tool" check
fresh; frag Bad_Name Added "A line."
expect "check: a bad file name fails" 1 "<number>-<slug>.md" "$tool" check
fresh; printf 'type: Added\n' > changelog/7-empty.md
expect "check: no text fails" 1 "no text" "$tool" check
fresh; printf 'type: Added\nOne.\n\nTwo.\n' > changelog/8-two.md
expect "check: a blank line inside fails" 1 "blank line" "$tool" check
fresh; printf 'no type line\ntext\n' > changelog/9-notype.md
expect "check: a missing type line fails" 1 "first line" "$tool" check
fresh; printf 'type: Added\nText.\n' > changelog/notes.txt
expect "check: a non-.md file fails" 1 "not a .md fragment" "$tool" check
fresh; printf 'type: Added\nText.\n' > "$work/linked.md"; ln -s "$work/linked.md" changelog/5-link.md
expect "check: a symbolic link fails" 1 "symbolic link" "$tool" check
fresh; ln -s "$work/does-not-exist.md" changelog/6-broken.md
expect "check: a broken symbolic link fails" 1 "symbolic link" "$tool" check
fresh; printf 'type: Added\nText.\n' > $'changelog/1-bad\n::error::forged.md'
out=$("$tool" check 2>&1); got=$?
if [ "$got" = 1 ] && ! grep -q '^::error::forged' <<< "$out"; then
    echo "ok:   check: newline in file name cannot forge a log command"
else
    echo "FAIL: check: newline file name (exit $got)"; printf '    %s\n' "${out//$'\n'/$'\n    '}"; failures=$((failures + 1))
fi

fresh; frag 12-fixed Fixed "Fixed thing."; frag 3-added Added "Added thing."; frag 10-added Added "Second added."
expect "assemble: groups and order" 0 "assembled" "$tool" assemble 0.1.177 2026-12-25
want=$'## [Unreleased]\n\n## [0.1.177] - 2026-12-25\n\n### Added\n\n- Added thing.\n- Second added.\n\n### Fixed\n\n- Fixed thing.\n\n## 0.1.0 (demo)'
if grep -qF -- "$want" <(cat CHANGELOG.md; echo); then echo "ok:   assemble: stable order (Added before Fixed, 3 before 10)"
else echo "FAIL: assemble: order"; cat CHANGELOG.md; failures=$((failures + 1)); fi
expect "assemble: fragments are deleted" 0 "" test -z "$(ls changelog)"
expect "assemble: older entries are kept" 0 "" grep -q '^- first$' CHANGELOG.md

fresh; cp CHANGELOG.md "$work/before"
expect "assemble: an empty folder" 0 "unchanged" "$tool" assemble 0.1.177 2026-12-25
expect "assemble: an empty folder leaves CHANGELOG.md alone" 0 "" cmp CHANGELOG.md "$work/before"
fresh; frag 5-bad Improved "A line."; cp CHANGELOG.md "$work/before"
expect "assemble: a bad fragment stops it" 1 "must be" "$tool" assemble 0.1.177 2026-12-25
expect "assemble: a bad fragment leaves CHANGELOG.md" 0 "" cmp CHANGELOG.md "$work/before"
expect "assemble: a bad fragment is not deleted" 0 "" test -f changelog/5-bad.md
fresh; frag 5-good Added "A line."; sed -i 's/^## \[Unreleased\]$/&\n\n- left over/' CHANGELOG.md
expect "assemble: entries left under Unreleased stop it" 1 "move each into a fragment" "$tool" assemble 0.1.177 2026-12-25
fresh; frag 5-good Added "A line."
expect "assemble: a bad version fails" 1 "version must" "$tool" assemble latest 2026-12-25
fresh; frag 5-multi Added $'First line\nsecond line'
"$tool" assemble 0.1.177 2026-12-25 > /dev/null
expect "assemble: a long entry is indented" 0 "" grep -qx '  second line' CHANGELOG.md
fresh; chmod 0644 CHANGELOG.md; frag 5-mode Added "Keep mode."
"$tool" assemble 0.1.177 2026-12-25 > /dev/null
mode=$(stat -c '%a' CHANGELOG.md)
if [ "$mode" = "644" ]; then echo "ok:   assemble: keeps CHANGELOG.md permissions (644)"
else echo "FAIL: assemble: CHANGELOG.md mode was $mode (wanted 644)"; failures=$((failures + 1)); fi
fresh; frag 5-awkfail Added "Fail awk."
mkdir -p "$work/bin" "$work/tmp"
printf '#!/bin/sh\nif [ "$1" = "-v" ]; then exit 1; fi\nexec /usr/bin/awk "$@"\n' > "$work/bin/awk"
chmod +x "$work/bin/awk"
cp CHANGELOG.md "$work/before"
TMPDIR="$work/tmp" PATH="$work/bin:$PATH" "$tool" assemble 0.1.177 2026-12-25 > /dev/null 2>&1; got=$?
if [ "$got" != 0 ] && [ -z "$(ls -A "$work/tmp")" ] && cmp -s CHANGELOG.md "$work/before"; then
    echo "ok:   assemble: failed awk leaves no temp file and keeps CHANGELOG.md"
else
    echo "FAIL: assemble: failed awk (exit $got, leftovers: $(ls -A "$work/tmp"))"; failures=$((failures + 1))
fi
fresh; frag 5-good Added "A line."
expect "notes: the unreleased entries" 0 "- A line." "$tool" notes

printf 'crates/chilpa-chiltuipa-media/src/lib.rs\n' > "$work/src.txt"; printf 'docs/x.md\n' > "$work/docs.txt"
printf 'crates/chilpa-chiltuipa-media/src/lib.rs\nchangelog/12-x.md\n' > "$work/withfrag.txt"
printf 'fix: x\n' > "$work/plain.txt"; printf 'fix: x\n\nNo changelog: internal.\n' > "$work/nochange.txt"
expect "pr: code without a fragment fails" 1 "no changelog/<number>-<slug>.md fragment" "$tool" pr --files "$work/src.txt" --text "$work/plain.txt"
expect "pr: the same, advisory, only warns" 0 "::warning" "$tool" pr --files "$work/src.txt" --text "$work/plain.txt" --advisory
expect "pr: code with a fragment passes" 0 "fragment is in the change" "$tool" pr --files "$work/withfrag.txt" --text "$work/plain.txt"
expect "pr: code with \"no changelog\" passes" 0 "no changelog" "$tool" pr --files "$work/src.txt" --text "$work/nochange.txt"
expect "pr: docs only passes" 0 "no user-visible code" "$tool" pr --files "$work/docs.txt" --text "$work/plain.txt"

if [ "$failures" != 0 ]; then echo "$failures failed"; exit 1; fi
echo "all passed"
