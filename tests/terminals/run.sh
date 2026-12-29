#!/bin/bash
# The terminal check: chiltuipa in a REAL terminal (tests/terminals/README in docs/test-plan.d/terminal-check.md).
#   run.sh TERMINAL [tmux]        TERMINAL: kitty, foot, xterm, vte (xfce4-terminal), ... (see terminals.sh)
# Needs in the environment: CHILTUIPA_BIN, LIBRARY_BIN (the example terminal_library), TERMCHECK, and the terminal.
# Writes to $CHECK_OUT/NAME: shots/*.png, steps/*.txt, stream.log, probe.txt, results.tsv, summary.md.
# Exit status 1 when a step is red.
set -u
here=$(cd "$(dirname "$0")" && pwd)
term=${1:?terminal}; via=${2:-direct}
name=$term; [ "$via" = tmux ] && name=$term-tmux
export CHECK_OUT=${CHECK_OUT:-/tmp/terminals}/$name
export CHILTUIPA_BIN LIBRARY_BIN TERMCHECK
rm -rf "$CHECK_OUT"; mkdir -p "$CHECK_OUT"/{shots,steps,home,music}
export HOME=$CHECK_OUT/home XDG_RUNTIME_DIR=$CHECK_OUT/run
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export LANG=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1 COLORTERM=truecolor
unset NO_COLOR
"$LIBRARY_BIN" "$CHECK_OUT/music"
# shellcheck source=terminals.sh
. "$here/terminals.sh"
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT

export MAIN_COMMAND="$CHILTUIPA_BIN --add $CHECK_OUT/music --log $CHECK_OUT/program.log"
if [ "$via" = tmux ]; then
  printf 'set -g status off\n' > "$CHECK_OUT/tmux.conf"   # the green status line is a colour of a cover
  export MAIN_COMMAND="tmux -f $CHECK_OUT/tmux.conf -L check new-session '$MAIN_COMMAND'"
  export PROBE_COMMAND="tmux -f $CHECK_OUT/tmux.conf -L probe new-session '$CHILTUIPA_BIN --probe; sleep 1'"
fi
TC=$TERMCHECK
: > "$CHECK_OUT/results.tsv"
result() { printf '%s\t%s\t%s\n' "$1" "$2" "$3" >> "$CHECK_OUT/results.tsv"; echo "$2  $1  $3"; }

start_display_$(display_of "$term")
WINCLASS=$(winclass_of "$term")
version=$(version_$term 2>&1 | head -1)
echo "terminal: $version ($via)"
launch_$term "$here/inner.sh" &
pids+=($!)

# 1. starts: the probe answer, and the first frame
t0=$(date +%s); probe=""
for _ in $(seq 60); do
  [ -f "$CHECK_OUT/probe.log" ] && {
sed -e 's/\x1b\[[0-9;?<>=]*[A-Za-z]//g' -e 's/\x1b[]_P][^\x1b\a]*\(\x1b\\\|\a\)//g' -e 's/\r//g' "$CHECK_OUT/probe.log" | tr -cd '[:print:]\n' > "$CHECK_OUT/probe.txt"
probe=$(grep -E "pictures|characters|no art" "$CHECK_OUT/probe.txt" | head -1)
    [ -n "$probe" ] && break; }
  sleep 0.5
done
cell=$(echo "$probe" | sed -n 's/.*cell \([0-9]*x[0-9]*\) px.*/\1/p'); cell=${cell:-10x20}
if ! echo "$probe" | grep -q " cell " && [ "$DISPLAY_KIND" = x11 ]; then
  # the terminal did not tell its cell size: from the size of its window
  eval "$(xdotool getwindowgeometry --shell "$(window_id)")"; read -r ROWS COLS < "$CHECK_OUT/size.txt"
  cell="$((WIDTH / COLS))x$((HEIGHT / ROWS))"
fi
CW=${cell%x*}; CH=${cell#*x}
read -r ROWS COLS < "$CHECK_OUT/size.txt" 2>/dev/null || { ROWS=30; COLS=120; }
echo "probe: $probe  size ${COLS}x${ROWS}  cell $cell"
RESIZES=""; OX=0; OY=0
size() { stat -c %s "$CHECK_OUT/stream.log" 2>/dev/null || echo 0; }
tc() { [ -f "$CHECK_OUT/stream.log" ] || return 1; "$TC" "$1" --log "$CHECK_OUT/stream.log" --cols "$COLS" --rows "$ROWS" --cell "${CW}x${CH}" $RESIZES "${@:2}"; }
screen_text() { tc text --to "$(size)"; }
wait_text() { for _ in $(seq "$2"); do screen_text | grep -q -- "$1" && return 0; sleep 1; done; return 1; }

expect=$(expected_probe "$term" "$via")
if echo "$probe" | grep -q -- "$expect"; then result "probe-protocol" green "$probe"; else result "probe-protocol" red "wanted \"$expect\", got: $probe"; fi
printf '%s\n' "$probe" > "$CHECK_OUT/probe-answer.txt"
case "$probe" in *Kitty*|*Sixel*|*Iterm*) BLOCKS="" ;; *) BLOCKS="--pixel-tiles" ;; esac
# On sixel and iTerm2 the home page moves by whole pages, so the last shelf ("Playlists of the week") shows 2 covers.
# Kitty and character art scroll row by row and keep at least 3 visible.
case "$probe" in *Sixel*|*Iterm*) SHELF_MIN=2 ;; *) SHELF_MIN=3 ;; esac
COUNT="--count"
# Through tmux the stream is tmux's own drawing (scroll regions, passthrough), which the screen model does not follow:
# the places come from the picture of the window and the count of pictures is not judged.
if [ "$via" = tmux ]; then BLOCKS="--pixel-tiles"; COUNT=""; fi

if wait_text "Colour Album" 40; then result "first-frame" green "$(( $(date +%s) - t0 )) s from the start of the terminal"; else result "first-frame" red "no page with albums in 40 s"; screen_text > "$CHECK_OUT/steps/first-frame.txt"; fi
sleep 3

verdict() { # NAME FROM TO TERMCHECK-ARGS...
  local n=$1 a=$2 b=$3; shift 3
  shot "$CHECK_OUT/shots/$n.png"
  local out; out=$(tc check --from "$a" --to "$b" --png "$CHECK_OUT/shots/$n.png" --origin "$OX,$OY" $BLOCKS "$@" 2>&1); local rc=$?
  echo "$out" > "$CHECK_OUT/steps/$n.txt"; screen_text >> "$CHECK_OUT/steps/$n.txt"
  if [ $rc = 0 ]; then result "$n" green "$(echo "$out" | head -1)"; else result "$n" red "$(echo "$out" | grep FAIL | head -2 | tr '\n' ' ')"; fi
}
step() { # NAME "ACTIONS" TERMCHECK-ARGS...
  local n=$1 act=$2; shift 2
  local a; a=$(size); eval "$act"; sleep 2; verdict "$n" "$a" "$(size)" "$@"
}
text_step() { # NAME "ACTIONS" "REGEXP the screen must show afterwards"
  local n=$1 act=$2 want=$3 before; before=$(screen_text | md5sum); eval "$act"; sleep 1.5
  if wait_text "$want" 6; then result "$n" green "screen shows: $want"; else result "$n" red "screen lacks: $want"; screen_text > "$CHECK_OUT/steps/$n.txt"; fi
  shot "$CHECK_OUT/shots/$n.png"
}
quiet_step() { # NAME "ACTIONS": the key is taken, no key code is typed on the screen as text, the program answers the next key
  local n=$1 act=$2; eval "$act"; sleep 1.5; screen_text > "$CHECK_OUT/steps/$n.txt"
  if grep -qE '\[[0-9;]*~|\^\[|\[[0-9;]+[A-Z]' "$CHECK_OUT/steps/$n.txt"; then result "$n" red "a key code was written on the screen as text"; else
    local before; before=$(screen_text | md5sum); send Down; sleep 1; [ "$(screen_text | md5sum)" != "$before" ] || { send Up; sleep 1; }
    if [ "$(screen_text | md5sum)" != "$before" ]; then result "$n" green "no garbage, the program answers the next key"; else result "$n" red "the program does not answer the next key"; fi
  fi
}
changed_step() { # NAME "ACTIONS": the screen must change
  local n=$1 act=$2 before; before=$(screen_text | md5sum); screen_text > "$CHECK_OUT/steps/$n.before.txt"; eval "$act"; sleep 1.5; screen_text > "$CHECK_OUT/steps/$n.txt"
  if [ "$(screen_text | md5sum)" != "$before" ]; then result "$n" green "screen changed"; else result "$n" red "nothing changed"; fi
  shot "$CHECK_OUT/shots/$n.png"
}

# 2-3. covers really on the screen; nothing sent again while idle
verdict "covers-home" 0 "$(size)" --min-tiles 3 --max-clears 3
step "idle" "sleep 3" --max-tiles 100 --max-clears 0 $COUNT --min-tiles 3
# 4. walk
step "down-shelves" "send Down Down Down Down" $COUNT --max-clears 0 --min-tiles "$SHELF_MIN"
step "search" "send slash t:'Colour Album 3' Return" --max-clears 2
text_step "album-page" "send Return" "Tone"
step "album-cover" "sleep 1" --min-tiles 1 $COUNT
step "back" "send Escape Escape Escape" $COUNT --min-tiles "$SHELF_MIN"
step "menu-over-cover" "send Down o" $COUNT
step "menu-closed" "send Escape" $COUNT --min-tiles "$SHELF_MIN"
# 6. keys
text_step "key-slash-search" "send slash t:'Colour'" "Colour"
changed_step "key-esc" "send Escape"
text_step "key-ctrl-c-question" "send ctrl+c" "Press Ctrl+C again"
changed_step "key-arrows-after-question" "send Down Down Up"
for f in F4 F5 F6; do quiet_step "key-$f" "send $f; sleep 1; send Escape"; done
# mouse: click on a cover (prefer tile 2, fall back to tile 1 when a paged shelf has 2 covers), then the wheel
shot "$CHECK_OUT/shots/mouse-find.png"
tiles_out=$(tc check --to "$(size)" --png "$CHECK_OUT/shots/mouse-find.png" $BLOCKS 2>/dev/null)
tile=$(printf '%s\n' "$tiles_out" | sed -n 's/^tile 2 at \([0-9]*\),\([0-9]*\) \([0-9]*\)x\([0-9]*\).*/\1 \2 \3 \4/p')
[ -n "$tile" ] || tile=$(printf '%s\n' "$tiles_out" | sed -n 's/^tile 1 at \([0-9]*\),\([0-9]*\) \([0-9]*\)x\([0-9]*\).*/\1 \2 \3 \4/p')
if [ "$DISPLAY_KIND" = wayland ]; then
  result "mouse-click" skipped "not driven: the headless compositor did not deliver the virtual pointer to the terminal (written down, not judged)"
  result "mouse-wheel" skipped "as above"
elif [ -n "$tile" ]; then
  read -r tx ty tw th <<< "$tile"
  px=$(( OX + (tx + tw / 2) * CW )); py=$(( OY + (ty + th / 2) * CH ))
  changed_step "mouse-click" "click $px $py"
  changed_step "mouse-wheel" "wheel $px $py up"
else result "mouse-click" red "no cover to click on"; fi
send Escape Escape
# 4b. resize
if can_resize; then
  a=$(size); resize_window; sleep 3
  read -r COLS ROWS <<< "$(window_cells)"; RESIZES="--resize $a:${COLS}x${ROWS}"
  step "resize" "sleep 2" --min-tiles 1 $COUNT
fi
# 7. the end
send Escape Escape colon t:q Return
for _ in $(seq 15); do [ -f "$CHECK_OUT/done.flag" ] && break; sleep 1; done
if [ -f "$CHECK_OUT/done.flag" ]; then result "quit-q" green "program left, exit code $(cat "$CHECK_OUT/exit-code.txt")"; else result "quit-q" red "the program did not end on :q"; fi
if [ -f "$CHECK_OUT/done.flag" ]; then
  if out=$(tc clean 2>&1); then result "end-clean-modes" green "no mode left on"; else result "end-clean-modes" red "$(echo "$out" | head -2 | tr '\n' ' ')"; fi
  if [ "$(cat "$CHECK_OUT/junk-bytes.txt")" = 0 ]; then result "end-no-junk" green "nothing typed into the shell"; else result "end-no-junk" red "typed into the shell: $(tr -d "\n" < "$CHECK_OUT/junk.txt")"; fi
  [ "$(cat "$CHECK_OUT/stty-before.txt")" = "$(cat "$CHECK_OUT/stty-after.txt")" ] && result "end-tty-state" green "tty settings as before" || result "end-tty-state" red "tty settings changed"
fi
shot "$CHECK_OUT/shots/end.png"
"$here/summary.sh" "$CHECK_OUT" "$term" "$via" "$version" "$probe" > "$CHECK_OUT/summary.md"
cat "$CHECK_OUT/summary.md"
! grep -q $'\tred\t' "$CHECK_OUT/results.tsv"
