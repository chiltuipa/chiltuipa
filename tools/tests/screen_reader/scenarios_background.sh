#!/bin/bash
# Music in the background (#38). Runs INSIDE the container, with a shell in the terminal:
#   BENCH_CMD="bash --norc" BENCH_SCENARIOS=scenarios_background.sh tools/tests/screen_reader/run.sh
# Scenarios, by name:
#   B1 leave: `:detach` gives the terminal back; the shell prompt and the sentence that the music goes on are spoken.
#   B2 come back: `chiltuipa` in the same terminal says that it is connected to the player, the first row is spoken,
#      the state of the music (playing, the place) is spoken, and nothing is said twice.
#   B3 the question about a player that does not answer is spoken whole, with its keys (see headless.sh section 11
#      for the same thing by screen text).
#   B4 the output went away: the sentence "The output X is gone. Paused at M:SS." is spoken once when the window
#      comes back, and is not spoken again by a redraw. Needs a sound server with a sink that can be removed: with
#      BENCH_PIPEWIRE=1 the container runs PipeWire with the null sink "bench" (output pipewire:bench), which the
#      scenario removes with `pactl unload-module ID` (a second sink "keep" stays, as the default); BENCH_SINK_OFF and BENCH_OUTPUT may name another
#      way. Without either it says "not run" in the report and counts as FAILED, never as passed (owner rule).
# shellcheck disable=SC1091
. /bench/lib.sh
: > "$RESULTS/report.md"
export XDG_CONFIG_HOME=/run/bench/prof/config XDG_DATA_HOME=/run/bench/prof/data XDG_CACHE_HOME=/run/bench/prof/cache CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1
run_line() { typeit "$1"; press Return; }
OUT=${BENCH_OUTPUT:-file:/run/bench/capture}

section "B1 leave: the window goes, the music stays"
run_line "/opt/chiltuipa --art off --add /music --output $OUT --log /run/bench/chiltuipa.log"
wait_said 'Morning Field|Stones' 120 || _result "Orca spoke at start" 1 "" "Orca did not speak at start"
press Return; settle 3 20
press colon; typeit "detach"; press Return; record ":detach"
spoken "the music going on in the background is said in words" 'background|keeps playing|goes on'
cursor_on "the cursor is on a shell line again" '[$#] *$|\$'
no_garbage "no drawing characters after leaving"

section "B2 come back: a new window finds the music"
run_line "/opt/chiltuipa --art off"; settle 3 20; collect; record "chiltuipa again"
spoken "the window says that it is connected to the player" 'Connected to the player in the background'
spoken "the first row is spoken" 'Morning Field|Stones|Home'
said_once "the connection is said once" 'Connected to the player'
press j; record "j in the window of the player"
spoken "j speaks a row" 'Morning Field|Stones|End of list'
cursor_on "the cursor is on the selected row" 'Morning Field|Stones'
press colon; typeit "detach"; press Return; record ":detach leaves the music running"

section "B3 a player that does not answer"
note "see tools/tests/daily/headless.sh section 11 (screen text); the spoken form is not run here"

section "B4 the output went away"
# PipeWire with the null sink "bench" (BENCH_PIPEWIRE=1, started by session.sh; a second sink "keep" stays as the default).
# The music of B1 and B2 plays to a file: it is ended, and a new player starts on the sink and plays a song.
# B4a: the window stays open when the sink is removed. B4b: the window is gone (:detach) and a new one comes back later.
BENCH_SINK_OFF_ORIG="${BENCH_SINK_OFF:-}"
if [ -n "${BENCH_PIPEWIRE:-}" ] && [ -z "${BENCH_SINK_OFF:-}" ]; then
  BENCH_SINK_OFF='pactl unload-module $(head -n1 /run/bench/sink.id)'; BENCH_OUTPUT=pipewire:bench
fi
sink_on() { pactl load-module module-null-sink sink_name=bench sink_properties=device.description=Bench > /run/bench/sink.id; }
# B4b gets a sink of its own that was never away: the order to start on a sink that came back is a different question
sink2_on() { pactl load-module module-null-sink sink_name=bench2 sink_properties=device.description=Bench2 > /run/bench/sink2.id; }
# a stream on the sink: a title that says "Playing" while the output is awaited proves nothing
stream_on() { # stream_on OUTPUT NAME
  local sk=${1#pipewire:} ix; ix=$(pactl list short sinks | awk -v s="$sk" '$2==s{print $1}')
  pactl list short sink-inputs | awk -v i="$ix" '$2==i' | grep -q .; _result "$2 ($sk has a stream)" $? "" "no stream on sink $sk (index $ix); inputs: $(pactl list short sink-inputs | tr '\n' '|')"
}
play_on_sink() {
  run_line "/opt/chiltuipa player --stop"; settle 3 20
  run_line "/opt/chiltuipa --art off --output ${1:-${BENCH_OUTPUT:-pipewire:bench}} --log /run/bench/b4.log"; settle 3 20
  press colon; typeit "go library"; press Return; press Home; press Return; press Return; record "a song plays on the sink"
  spoken "the song plays" 'playing: '
  sleep 8
  stream_on "${1:-${BENCH_OUTPUT:-pipewire:bench}}" "the song runs on the sink"
}
if [ -n "${BENCH_SINK_OFF:-}" ]; then
  [ -n "${BENCH_PIPEWIRE:-}" ] && sink2_on
  play_on_sink
  note "files of the player: $(find /run/bench/home /run/bench/prof /run/xdg /run/bench/xdg -type f \( -name '*.log' -o -name '*log*' \) 2>/dev/null | head -8 | tr '\n' ' ')"
  press colon; typeit "outputs"; press Return; settle 3 20; collect; record ":outputs before the sink goes (the sink must stand there as chosen)"; press Escape
  note "player log before the sink goes: $(grep -ahE 'player\.|sink|alsa\.(pcm|params)|output' $(find /run/bench /tmp -name '*.log' -newer /run/bench/ready 2>/dev/null | grep -v -e orca -e speechd -e xvfb -e atspi -e term -e wireplumber -e pipewire) 2>/dev/null | tail -n 12 | cut -c1-200 | tr '\n' '|')"
  bash -c "$BENCH_SINK_OFF"; sleep 12; collect; record "the sink is removed while the window is open"
  note "player log after: $(grep -ahE 'player\.|sink|alsa\.|output|gone' $(find /run/bench /tmp -name '*.log' -newer /run/bench/ready 2>/dev/null | grep -v -e orca -e speechd -e xvfb -e atspi -e term -e wireplumber -e pipewire) 2>/dev/null | tail -n 10 | cut -c1-200 | tr '\n' '|')"
  spoken "B4a the output that went away is named, with the place (window open)" 'The output .* is gone\. Paused at [0-9]+:[0-9]{2}\.'
  said_once "B4a and said once" 'is gone\. Paused at'
  press Escape; press Escape; press Escape
  # the window of B4a is still the program on this terminal: leave it, or the next command line would be typed into it
  press colon; typeit "q"; press Return; settle 3 20; run_line "/opt/chiltuipa player --stop"; settle 3 20
  if [ -n "${BENCH_PIPEWIRE:-}" ] && [ -z "${BENCH_SINK_OFF_ORIG:-}" ]; then
    B4B_SINK=pipewire:bench2; play_on_sink pipewire:bench2; SINK_OFF_B='pactl unload-module $(head -n1 /run/bench/sink2.id)'
  else sink_on; sleep 3; play_on_sink; SINK_OFF_B="$BENCH_SINK_OFF"; fi
  press colon; typeit "detach"; press Return; settle 3 20; sleep 3
  stream_on "${B4B_SINK:-pipewire:bench}" "the music goes on on the sink after :detach"
  note "player log after :detach: $(tail -n 8 /run/bench/home/.local/state/chiltuipa/player.log 2>/dev/null | cut -c1-220 | tr '\n' '|')"
  bash -c "$SINK_OFF_B"; sleep 12
  note "player log after the sink went: $(tail -n 12 /run/bench/home/.local/state/chiltuipa/player.log 2>/dev/null | cut -c1-220 | tr '\n' '|')"
  run_line "/opt/chiltuipa --art off"; settle 4 30; collect; record "a window while the output is gone"
  spoken "B4b the output that went away is named, with the place (window came back)" 'The output .* is gone\. Paused at [0-9]+:[0-9]{2}\.'
  said_once "B4b and said once" 'is gone\. Paused at'
  no_garbage "no drawing characters in what is said"
else
  _result "B4 the sentence about an output that went away" 1 "" "NOT RUN: no BENCH_PIPEWIRE (or BENCH_SINK_OFF), and a check that did not run is a failed check"
  note "B4 NOT RUN: it needs BENCH_PIPEWIRE=1, a sound server with a sink that can be removed"
fi
finish
