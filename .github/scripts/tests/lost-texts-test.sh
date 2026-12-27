#!/bin/bash
# Tests of lost-texts.sh: a really removed text turns it red, a text that only moved or was added does not.
set -uo pipefail
tool=$(cd "$(dirname "$0")/.." && pwd)/lost-texts.sh
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failures=0
expect() { # name want-exit want-text command...
    local name=$1 want=$2 text=$3 out got
    shift 3
    out=$("$@" 2>&1); got=$?
    if [ "$got" != "$want" ] || { [ -n "$text" ] && ! grep -qF -- "$text" <<< "$out"; }; then
        echo "FAIL: $name (exit $got, wanted $want, wanted text: $text)"; failures=$((failures + 1))
    else
        echo "ok:   $name"
    fi
}
po=crates/chilpa-i18n/translations/de/LC_MESSAGES/chilpa.po
fresh() { # a git folder holding one catalog
    rm -rf "$work/c"; mkdir -p "$work/c/$(dirname "$po")"
    printf 'msgid "Played in the last 7 days"\nmsgstr ""\n\nmsgid "Player"\nmsgstr ""\n\nmsgid "Player bar"\nmsgstr ""\n' > "$work/c/$po"
    git -C "$work/c" init -q; git -C "$work/c" add -A
    git -C "$work/c" -c commit.gpgsign=false -c user.name=t -c user.email=t@example.invalid commit -q -m base
}
fresh; expect "nothing changed" 0 "" "$tool" "$work/c"
fresh; printf 'msgid "Played together once"\nmsgstr ""\n\n' >> "$work/c/$po"; expect "a text of ours added" 0 "" "$tool" "$work/c"
fresh; printf 'msgid "Played in the last 7 days"\nmsgstr ""\n\nmsgid "Played together once"\nmsgstr ""\n\nmsgid "Player"\nmsgstr ""\n\nmsgid "Player bar"\nmsgstr ""\n' > "$work/c/$po"; expect "ours inserted before Player: only moved" 0 "" "$tool" "$work/c"
fresh; printf 'msgid "Player bar"\nmsgstr ""\n\nmsgid "Player"\nmsgstr ""\n\nmsgid "Played in the last 7 days"\nmsgstr ""\n' > "$work/c/$po"; expect "reordered" 0 "" "$tool" "$work/c"
fresh; printf 'msgid "Played in the last 7 days"\nmsgstr ""\n\nmsgid "Player bar"\nmsgstr ""\n' > "$work/c/$po"; expect "a text of Chilpa's removed" 1 'msgid "Player"' "$tool" "$work/c"
fresh; rm "$work/c/$po"; expect "a catalog gone" 1 'msgid "Player bar"' "$tool" "$work/c"
rm -rf "$work/c"; mkdir -p "$work/c"; git -C "$work/c" init -q; expect "no catalog at all: an error, not nothing lost" 1 "nothing was checked" "$tool" "$work/c"
[ "$failures" = 0 ] && echo "lost-texts-test: all ok" || { echo "lost-texts-test: $failures failed"; exit 1; }
