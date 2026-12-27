#!/bin/bash
# Helpers for the screen reader bench. Runs INSIDE the container.
# shellcheck disable=SC1091
. /run/bench/env
# Character ranges and cutting by characters need it; without it a range is a set of bytes.
export LC_ALL=C.UTF-8
LOG=/run/bench/speech.log
RESULTS=${RESULTS:-/run/bench/results}
mkdir -p "$RESULTS"
PASS=0 FAIL=0 XFAIL=0 XPASS=0
SAID=""        # what was spoken after the last key, one utterance per line
SAID_FLAT=""   # the same, whitespace collapsed to single spaces

A11Y=$(busctl --user call org.a11y.Bus /org/a11y/bus org.a11y.Bus GetAddress | sed 's/^s "\(.*\)"$/\1/')
ab() { busctl --address="$A11Y" "$@"; }

# Find the first accessible object with role 60 (terminal) below an application.
find_role() { # bus path role depth
  local bus=$1 path=$2 want=$3 d=$4 role kids
  role=$(ab call "$bus" "$path" org.a11y.atspi.Accessible GetRole 2>/dev/null | awk '{print $2}')
  [ "$role" = "$want" ] && { echo "$bus $path"; return 0; }
  [ "$d" -ge 12 ] && return 1
  kids=$(ab call "$bus" "$path" org.a11y.atspi.Accessible GetChildren 2>/dev/null | sed 's/^a(so) [0-9]*//')
  local arr=()
  eval "arr=($kids)" 2>/dev/null || return 1
  local i
  for ((i = 0; i + 1 < ${#arr[@]}; i += 2)); do
    find_role "${arr[i]}" "${arr[i + 1]}" "$want" $((d + 1)) && return 0
  done
  return 1
}
find_terminal() {
  local apps
  apps=$(ab call org.a11y.atspi.Registry /org/a11y/atspi/accessible/root org.a11y.atspi.Accessible GetChildren | sed 's/^a(so) [0-9]*//')
  eval "apps=($apps)"
  local i
  for ((i = 0; i + 1 < ${#apps[@]}; i += 2)); do
    find_role "${apps[i]}" "${apps[i + 1]}" 60 0 && return 0
  done
  return 1
}
TERM_OBJ=$(find_terminal) || { echo "no terminal on the AT-SPI bus" >&2; exit 2; }

# The line the terminal's caret is on, ASCII-safe (busctl escapes other bytes).
caret_line_text() {
  local off
  off=$(ab get-property $TERM_OBJ org.a11y.atspi.Text CaretOffset | awk '{print $2}')
  ab call $TERM_OBJ org.a11y.atspi.Text GetStringAtOffset iu "$off" 3 | sed 's/^(*sii)* "\(.*\)" [0-9-]* [0-9-]*$/\1/; s/\\n$//'
}
caret_line_no() {
  local off pre
  off=$(ab get-property $TERM_OBJ org.a11y.atspi.Text CaretOffset | awk '{print $2}')
  pre=$(ab call $TERM_OBJ org.a11y.atspi.Text GetText ii 0 "$off")
  grep -o '\\n' <<<"$pre" | wc -l
}
screen_text() { # whole terminal text, newlines kept
  ab call $TERM_OBJ org.a11y.atspi.Text GetText ii 0 100000 | sed 's/^s "//; s/"$//' | sed 's/\\n/\n/g; s/\\"/"/g'
}

size() { stat -c %s "$LOG"; }
# Wait until the speech log has not grown for QUIET seconds (at most MAX).
settle() {
  local quiet=${1:-1.5} max=${2:-10} last now n=0 t
  last=$(size)
  t=$(date +%s.%N)
  while :; do
    sleep 0.25
    now=$(size)
    if [ "$now" != "$last" ]; then last=$now; t=$(date +%s.%N); fi
    if awk -v a="$t" -v b="$(date +%s.%N)" -v q="$quiet" 'BEGIN{exit !(b-a>=q)}'; then break; fi
    n=$((n + 1)); [ $n -gt $((max * 4)) ] && break
  done
}
mark() { MARK=$(size); }
collect() {
  SAID=$(tail -c +$((MARK + 1)) "$LOG")
  SAID_FLAT=$(tr '\n' ' ' <<<"$SAID" | tr -s ' ' | sed 's/^ //; s/ $//')
  printf '%s\n' "$SAID" > "$RESULTS/last-said.txt"
}
# press KEY...: send xdotool keys, wait for speech to settle, fill SAID.
press() { settle 1; mark; xdotool key --delay 80 "$@"; settle 1.5; collect; }
# typeit TEXT: type literal text.
typeit() { settle 1; mark; xdotool type --delay 60 -- "$1"; settle 1.5; collect; }
# wait_said REGEX SECONDS: until it is in the log, without pressing anything.
wait_said() { local n=0; until grep -qiE -- "$1" "$LOG"; do sleep 1; n=$((n + 1)); [ "$n" -ge "$2" ] && return 1; done; settle 2 20; }
# Start of a section: name, for the report.
section() { OURS=0; echo; echo "== $1"; printf '\n## %s\n\n' "$1" >> "$RESULTS/report.md"; }
note() { printf -- '- %s\n' "$*" >> "$RESULTS/report.md"; }
record() { # label: put what was spoken in the report
  printf -- '- **%s**: spoken `%s`\n' "$1" "$(cut -c1-300 <<<"$SAID_FLAT")" >> "$RESULTS/report.md"
}

# check NAME CONDITION-RESULT(0/1) [ISSUE]: an assertion; ISSUE marks a known bug (expected to fail).
_result() { # name ok issue detail; an issue written ~#N is observed only: flaky by cause, never fails the run
  local name=$1 ok=$2 issue=${3:-} detail=${4:-}
  if [ "${issue:0:1}" = "~" ]; then
    [ "$ok" = 0 ] && { echo "seen  $name ($issue)"; printf -- "- observed ok (flaky until ${issue#~} is fixed): %s\n" "$name" >> "$RESULTS/report.md"; } || { echo "seen-not $name ($issue)"; printf -- "- observed not ok, known ${issue#~}: %s\n" "$name" >> "$RESULTS/report.md"; }
    return 0
  fi
  if [ "$ok" = 0 ]; then
    if [ -n "$issue" ]; then XPASS=$((XPASS + 1)); echo "XPASS $name (known bug $issue now passes; remove the marker)"; printf -- '- XPASS %s (%s fixed?)\n' "$name" "$issue" >> "$RESULTS/report.md"
    else PASS=$((PASS + 1)); echo "ok    $name"; printf -- '- ok: %s\n' "$name" >> "$RESULTS/report.md"; fi
  else
    if [ -n "$issue" ]; then XFAIL=$((XFAIL + 1)); echo "xfail $name ($issue)"; printf -- '- known bug %s: %s\n' "$issue" "$name" >> "$RESULTS/report.md"
    else FAIL=$((FAIL + 1)); echo "FAIL  $name :: $detail"; printf -- '- FAIL: %s :: %s\n' "$name" "$detail" >> "$RESULTS/report.md"; fi
  fi
}
# Assertions on SAID. The last argument may be a known-bug marker, written as BUG=owner/repo#N or BUG=#N.
_bug() { local a; for a in "$@"; do case $a in BUG=*) echo "${a#BUG=}"; return;; esac; done; }
spoken() { # spoken NAME REGEX [BUG=]
  local bug; bug=$(_bug "$@")
  grep -qiE -- "$2" <<<"$SAID_FLAT" && OURS=1; grep -qiE -- "$2" <<<"$SAID_FLAT"; _result "$1" $? "$bug" "expected /$2/ in: $(cut -c1-200 <<<"$SAID_FLAT")"
}
# Whether more was spoken than the keys themselves: a terminal that only echoes them makes Orca say "j", "return"
# or "escape", and that proves nothing about a program.
heard() {
  awk '{ for (i = 1; i <= NF; i++) if (length($i) > 1 && $i !~ /^(\^\[.*|\033.*|return|escape|left|right|shift|control|tab|space|backspace|page|up|down|home|end|blank)$/) found = 1 } END { exit !found }' <<<"$SAID_FLAT"
}
not_spoken() { # not_spoken NAME REGEX [BUG=]: fails when nothing was spoken at all, since silence proves nothing
  local bug; bug=$(_bug "$@")
  heard && ! grep -qiE -- "$2" <<<"$SAID_FLAT"; _result "$1" $? "$bug" "nothing spoken, or unexpected /$2/ in: $(cut -c1-200 <<<"$SAID_FLAT")"
}
said_once() { # said_once NAME REGEX [BUG=]: exactly one match in what was spoken
  local bug n; bug=$(_bug "$@")
  n=$(grep -oiE -- "$2" <<<"$SAID_FLAT" | wc -l)
  [ "$n" = 1 ]; _result "$1" $? "$bug" "expected /$2/ once, found $n times in: $(cut -c1-200 <<<"$SAID_FLAT")"
}
silent() { # silent NAME: nothing at all was spoken, after a sentence of ours was spoken in this section (silence from a mute program proves nothing)
  local bug; bug=$(_bug "$@")
  [ "${OURS:-0}" = 1 ] && [ -z "$SAID_FLAT" ]; _result "$1" $? "$bug" "no sentence of ours before, or spoken without a key: $(cut -c1-200 <<<"$SAID_FLAT")"
}
something_spoken() { # no silent state change
  local bug; bug=$(_bug "$@")
  heard; _result "$1" $? "$bug" "nothing was spoken"
}
# Box drawing, block elements, braille, private use, and the words a reader says for them.
# For grep -P, all by number: private use characters are invisible written out, and were once lost that way.
GARBAGE='[\x{2500}-\x{25FF}\x{2800}-\x{28FF}\x{E000}-\x{F8FF}\x{1CC00}-\x{1CEBF}\x{1FB00}-\x{1FBFF}]|\bescape\b|\bbox(es)?\b|characters? ?$|[0-9]+ [^ ]{1,2} characters'
no_signs() { # no_signs NAME: no name of an emoji or a mark and no such character was spoken; silence is fine, the caller counts rows
  ! grep -qiP 'house|building|headphone|full-?width|private use|combining|diacritic|replacement|[\x{0300}-\x{036F}\x{1F300}-\x{1FAFF}\x{FF01}-\x{FF5E}\x{10EEEE}]' <<<"$SAID_FLAT"
  _result "$1" $? "" "a sign was spoken in: $(cut -c1-200 <<<"$SAID_FLAT")"
}
no_garbage() { # fails when nothing was spoken at all
  local bug; bug=$(_bug "$@")
  heard && ! grep -qP -- "$GARBAGE" <<<"$SAID_FLAT"; _result "$1" $? "$bug" "nothing spoken, or garbage in: $(grep -oP -- ".{0,20}($GARBAGE).{0,20}" <<<"$SAID_FLAT" | head -3 | tr '\n' '|')"
}
cursor_on() { # cursor_on NAME TEXT [BUG=]: the terminal caret is on the line holding TEXT
  local bug line; bug=$(_bug "$@")
  line=$(caret_line_text)
  grep -qE -- "$2" <<<"$line"; _result "$1" $? "$bug" "caret line is: $(cut -c1-120 <<<"$line") (line $(caret_line_no))"
}
# A row, as a list of words, is the line the cursor is on. The words of two letters or more, without quotes.
row_words() { caret_line_text | tr -cs 'A-Za-z0-9' ' ' | cut -c1-40 | sed 's/^ *//; s/ *$//'; }
# speaks_sheet_line NAME TITLE: what was spoken holds the first three words of the line under the title of the sheet,
# which is where the cursor stands, so a key speaks one line of the sheet and not just "something".
speaks_sheet_line() {
  local bug words line; bug=$(_bug "$@")
  line=$(screen_text | awk -v t="$2" 'seen {print; exit} index($0, t) {seen = 1}')
  words=$(tr -cs 'A-Za-z0-9' ' ' <<<"$line" | awk '{print $1, $2, $3}' | sed 's/ *$//')
  [ -n "$words" ] && grep -qiE -- "${words// /.*}" <<<"$SAID_FLAT"; _result "$1" $? "$bug" "line under the title: $line; spoken: $(cut -c1-200 <<<"$SAID_FLAT")"
}
# rows_speak PAGE: down and up with the arrows and with j and k, each time the row under the cursor is what is
# spoken; at an end of the list that is said instead. MOVES is how many of the seven keys must have moved, that is, brought the cursor to another row.
rows_speak() { # rows_speak PAGE MOVES
  local key words last moves=0
  press Home; last=$(row_words)
  for key in Down j Down j k Up k; do
    press "$key"; record "$key on the page: $1"
    words=$(row_words | awk '{print $1, $2}' | sed 's/ *$//')
    if grep -qiE 'End of list|Start of list' <<<"$SAID_FLAT"; then _result "$key at an end of the page $1 says so" 0
    else
      [ "$(row_words)" = "$last" ] || moves=$((moves + 1)); last=$(row_words)
      [ -n "$words" ] && grep -qiE -- "${words/ /.*}" <<<"$SAID_FLAT"; _result "$key speaks the row under the cursor ($1: $words)" $? "" "spoken: $(cut -c1-200 <<<"$SAID_FLAT")"
    fi
  done
  [ "$moves" -ge "$2" ]; _result "the caret moved through the page (claims no speech): $1" $? "" "only $moves of 7 keys moved"
}
finish() {
  printf '\n%s\n' "passed=$PASS failed=$FAIL known-bugs=$XFAIL fixed-known-bugs=$XPASS" | tee -a "$RESULTS/report.md"
  [ "$FAIL" = 0 ] && [ "$XPASS" = 0 ]
}
