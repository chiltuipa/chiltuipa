#!/bin/bash
# Music without a window (#38), with the real program: play, :detach, close the terminal, come back,
# control it, leave a hundred times, kill the window, kill the player, two windows, media keys, stop.
# headless.sh -b PROGRAM [-o OUTDIR] [-n TIMES] [-m MUTANT] (sections 13 and 14 need a C compiler; section 10 mutant: h10-novol; section 11 mutants: h11-nostop, h11-nocont, h11-yes); sound goes to a file, the session bus is private.
# shellcheck disable=SC2155,SC1091
set -u
HERE=$(cd "$(dirname "$0")" && pwd); export HERE
BIN=; OUT=; TIMES=100; MUTANT=
m() { case ",$MUTANT," in *",$1,"*) return 0;; esac; return 1; }
while getopts b:o:n:m: o; do case $o in b) BIN=$OPTARG;; o) OUT=$OPTARG;; n) TIMES=$OPTARG;; m) MUTANT=$OPTARG;; *) exit 2;; esac; done
[ -n "$BIN" ] && [ -x "$BIN" ] || { echo "-b PROGRAM is needed" >&2; exit 2; }
BIN=$(readlink -f "$BIN")
OUT=${OUT:-/var/tmp/chiltuipa-headless-$$}; mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd); RESULTS=$OUT
SOCK=$OUT/tmux.sock; : >"$OUT/report.txt"
. "$HERE/lib.sh"
export LC_ALL=C.UTF-8
P=$OUT/p
note "mutants: ${MUTANT:-none}"
note "program: $BIN ($("$BIN" --version 2>&1 | head -1)); output: $OUT; mutant: ${MUTANT:-none}"

mkdir -p "$P"/{tmp,run,config/chiltuipa}; chmod 700 "$P/run"
echo "start = albums" >"$P/config/chiltuipa/config"
in_profile() { env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS="$BUS" CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME="$P/config" XDG_DATA_HOME="$P/data" \
    XDG_CACHE_HOME="$P/cache" XDG_STATE_HOME="$P/state" TMPDIR="$P/tmp" XDG_RUNTIME_DIR="${RUNTIME:-$P/run}" ${PRESSURE_SO:+LD_PRELOAD=$PRESSURE_SO} "$@"; }
export -f in_profile; export BIN P
# The pids that listen on the player's socket, as the kernel says; one line for each player.
players() { ss -xlpnH 2>/dev/null | grep -F "$P/run/chiltuipa/" | grep -oE 'pid=[0-9]+' | cut -d= -f2 | sort -u; }
cleanup() {
    T kill-server 2>/dev/null; T2 kill-server 2>/dev/null
    in_profile "$BIN" player --stop >/dev/null 2>&1
    local pid; for pid in $(players); do kill -9 "$pid"; done
    bus_stop
}
trap cleanup EXIT
bus_start || { echo "no private session bus" >&2; exit 2; }; export BUS
MUSIC=$OUT/music
if [ ! -e "$MUSIC/.done" ]; then
    for i in 1 2 3; do tone "$MUSIC/Long Band/Hours/0$i - Hour $i.flac" 1500 $((200 + 50 * i)) "Long Band" "Long Band" "Hours" "Hour $i" "$i" 2020 || exit 2; done
    touch "$MUSIC/.done"
fi

# window [ARGS]: the program in a fresh terminal, as a person starts it; what it leaves behind stays on the screen.
window() {
    T kill-server 2>/dev/null; sleep 0.1
    T -f /dev/null new-session -d -s chilpa -x 100 -y 30 "bash -c 'in_profile $BIN --log $P/log $*; echo left with \$?; sleep 3600'"
}
T2() { tmux -S "$OUT/tmux2.sock" "$@"; }
window2() { T2 -f /dev/null new-session -d -s chilpa -x 100 -y 30 "bash -c 'in_profile $BIN --log $P/log2; echo left with \$?; sleep 3600'"; }
wait2() { local u=$(( $(now) + ${2:-15} * 1000 )); while :; do T2 capture-pane -p -t chilpa | grep -qF -- "$1" && return 0; [ "$(now)" -gt "$u" ] && return 1; sleep 0.1; done; }
capture() { find "$P/tmp" "$P/data" "$P/cache" "$P/run" -type f -name '*captur*' 2>/dev/null | head -1; }
size() { stat -c %s "$1" 2>/dev/null || echo 0; }
sounds() { local a b; a=$(size "$CAP"); sleep 1; b=$(size "$CAP"); [ "$b" -gt "$a" ]; }
# mp_stays STATUS: the desktop shows it within 5 s and it is still shown 2 s later (a one-second flip back is a fault).
mp_stays() { mp_wait_status "$1" 5 || return 1; sleep 2; [ "$(mp_status)" = "$1" ]; }
# cycle LABEL: Play, Pause, PlayPause, Next, Stop ten times by media keys; one check, naming the first step that failed.
cycle() {
    local i k bad= m=org.mpris.MediaPlayer2.Player
    for i in 1 2 3 4 5 6 7 8 9 10; do
        mpris call "$MP" "$OBJ" $m Play >/dev/null; mp_stays Playing || { bad="round $i Play: $(mp_status)"; break; }
        sounds || { bad="round $i Play: the sound file does not grow"; break; }
        mpris call "$MP" "$OBJ" $m Pause >/dev/null; mp_stays Paused || { bad="round $i Pause: $(mp_status)"; break; }
        mpris call "$MP" "$OBJ" $m PlayPause >/dev/null; mp_stays Playing || { bad="round $i PlayPause: $(mp_status)"; break; }
        for k in Previous Previous Next; do mpris call "$MP" "$OBJ" $m $k >/dev/null; sleep 0.5; done
        mp_stays Playing || { bad="round $i Next: $(mp_status)"; break; }
        # Stop shows as Paused on the desktop in a window of its own as well (Chilpa keeps the place); what counts is that the sound stops and Play brings it back.
        mpris call "$MP" "$OBJ" $m Stop >/dev/null; mp_stays Paused || { bad="round $i Stop: $(mp_status)"; break; }
        ! sounds || { bad="round $i Stop: the sound file still grows"; break; }
    done
    [ -z "$bad" ]; check "$1 Play, Pause, PlayPause, Next, Stop ten times" $? "$bad"
}
one_player() { local n; n=$(players | wc -l); [ "$n" = 1 ]; check "$1" $? "$n players: $(players | tr '\n' ' ')"; }
# watch_gap FILE MS: the longest time (ms) in which the sound file did not grow, looked at every 5 ms.
watch_gap() { perl -MTime::HiRes=time,sleep -e 'my($f,$ms)=@ARGV; my $end=time+$ms/1000; my($s,$t,$max)=(-s $f,time,0); while(time<$end){ sleep 0.005; my $n=-s $f; if($n!=$s){ my $d=time-$t; $max=$d if $d>$max; ($s,$t)=($n,time) } } my $d=time-$t; $max=$d if $d>$max; printf "%d\n",$max*1000' "$1" "$2"; }

note "== 1: play in an ordinary window"
window --output file:capture
wait_for "No music yet" 20; typeline ":add $MUSIC"
seen "H1 the record is there" "Hours  Long Band" 40
key Home Enter; sleep 1; key Enter
seen "H1 it plays" "Hour 1" 10; mp_wait_status Playing 10; check "H1 the desktop sees it play" $? "$(mp_status)"
sleep 2; CAP=$(capture); [ -n "$CAP" ]; check "H1 the sound goes to a file" $? "no capture file"
typeline ":vol 40"; seen "H1 volume is set" "volume 40%" 5
[ -z "$(players)" ]; check "H1 an ordinary window opens no socket" $?
quietest=$(watch_gap "$CAP" 3000)

note "== 2: :detach"
INODE=$(stat -c %i "$CAP"); BEFORE=$(size "$CAP")
watch_gap "$CAP" 6000 >"$OUT/gap" & W=$!
sleep 1; p1=$(mp_position); t1=$(now)
if [ "$MUTANT" = quit-for-detach ]; then typeline ":q"; else typeline ":detach"; fi
seen "H2 it says that the music plays on" "still running in the background" 10
seen "H2 the shell has its prompt back" "left with 0" 5
terminal_clean "H2 the terminal is as it was"
wait $W; gap=$(cat "$OUT/gap"); note "      longest pause of the sound file: $gap ms at :detach, $quietest ms in ordinary playing"
[ "$gap" -le $((quietest + 60)) ]; check "H2 no gap at :detach" $? "$gap ms against $quietest ms"
[ "$(stat -c %i "$CAP")" = "$INODE" ] && [ "$(size "$CAP")" -gt "$BEFORE" ]; check "H2 the same stream goes on" $? "the file was made anew or stands still"
one_player "H2 one player answers"
T kill-server; sleep 1.5
sounds; check "H2 the terminal is closed and it still sounds" $?
p2=$(mp_position); t2=$(now); d=$(( (p2 - p1) / 1000 - (t2 - t1) ))
[ "${d#-}" -lt 1500 ]; check "H2 the place is where it must be" $? "off by $d ms"
# What was heard is the song without a missing or doubled sample: a sine keeps its phase.
note "== 3: media keys with no window"
mpris call "$MP" "$OBJ" org.mpris.MediaPlayer2.Player PlayPause; mp_wait_status Paused 5; check "H3 pause from the desktop" $? "$(mp_status)"
mpris call "$MP" "$OBJ" org.mpris.MediaPlayer2.Player PlayPause; mp_wait_status Playing 5; check "H3 play from the desktop" $? "$(mp_status)"

note "== 4: a new window finds it"
PLAYER=$(players)
if m h4-blind; then mkdir -p "$P/run2"; chmod 700 "$P/run2"; export RUNTIME=$P/run2; window; unset RUNTIME; else window; fi
seen "H4 the window shows the song" "Hour 1" 15
seen "H4 it says that it is connected" "background" 5
seen "H4 the volume came along" "volume 40%" 5
s=$(prog); m=$(( $(mp_position) / 1000000 )); d=$((m - ${s:-9999})); [ "${d#-}" -le 2 ]; check "H4 the time is the player's" $? "window ${s:-none}, player $m"
clock_moves "H4 the clock moves"
one_player "H4 still one player"; [ "$(players)" = "$PLAYER" ]; check "H4 it is the same one" $?
m h4-keys || key Space; mp_wait_status Paused 5; check "H4 pause from the window" $? "$(mp_status)"
m h4-keys || key Space; mp_wait_status Playing 5; check "H4 play from the window" $? "$(mp_status)"
m h4-next || key C-Right; seen "H4 the next song" "Hour 2" 5
u=$(( $(now) + 5000 )); while [ "$(mp_title)" != "Hour 2" ] && [ "$(now)" -lt "$u" ]; do sleep 0.1; done; [ "$(mp_title)" = "Hour 2" ]; check "H4 the player went on too" $? "$(mp_title)"
m h4-vol || typeline ":vol 55"; seen "H4 the volume from the window" "volume 55%" 5
m h4-seek || typeline ":seek 300"; sleep 1; s=$(prog); [ "${s:-0}" -ge 299 ] && [ "${s:-0}" -le 305 ]; check "H4 a jump in the song" $? "$s"
if m h4-qa; then typeline ":q"; else typeline ":detach"; fi; seen "H4 :detach says that the music plays on" "still running in the background" 10; mp_wait_status Playing 3; check "H4 :detach leaves it playing" $?

note "== 4b: a window that joins late shows the player's time"
sleep 21
window
seen "H4b the late window shows the song" "Hour 2" 15; sleep 1
s=$(prog); m=$(( $(mp_position) / 1000000 )); d=$((m - ${s:-9999})); [ "${d#-}" -le 2 ]; check "H4b the time of a window that joins 20 s after the last change is the player's" $? "window ${s:-none}, player $m"
typeline ":detach"; seen "H4b :detach leaves the music" "still running in the background" 10

note "== 5: two windows"
window; wait_for "Hour 2" 15; m h5-no2 || window2; wait2 "Hour 2"; check "H5 the second window has the song" $?
m h5-follow || key C-Right; wait2 "Hour 3" 5; check "H5 the second window follows the first" $?
m h5-steer || T2 send-keys -t chilpa Space; mp_wait_status Paused 5; m h5-steer || T2 send-keys -t chilpa Space; mp_wait_status Playing 5; check "H5 the second one steers too" $?
wpid=$(pgrep -f -- "^$BIN --log $P/log2" | head -1); if m h5-killplayer; then wpid=$PLAYER; fi
[ -n "$wpid" ] && kill -9 "$wpid" && sleep 1 && ! kill -0 "$wpid" 2>/dev/null; check "H5 the second window is killed" $? "pid ${wpid:-not found}"
T2 kill-server 2>/dev/null
mp_wait_status Playing 3; check "H5 a killed window does not stop the music" $? "$(mp_status)"; clock_moves "H5 the first window goes on"
one_player "H5 one player"

note "== 6: $TIMES times leaving and coming back"
bad=0 i=0; fd0=$(find "/proc/$PLAYER/fd" 2>/dev/null | wc -l); rss0=$(awk '/VmRSS/{print $2}' "/proc/$PLAYER/status")
while [ $i -lt "$TIMES" ]; do
    i=$((i + 1)); window
    wait_for "Hour" 15 || { bad=$((bad + 1)); note "      round $i: no song on the screen"; snap "round-$i"; }
    case $((i % 3)) in 0) T kill-server;; 1) typeline ":detach"; wait_for "still running in the background" 10 || { bad=$((bad + 1)); note "      round $i: detach"; };; 2) typeline ":detach"; wait_for "still running in the background" 10 || { bad=$((bad + 1)); note "      round $i: q"; };; esac
    m h6-kill && [ $i = 2 ] && kill -9 "$(players)"; sleep 0.3
    [ "$(players)" = "$PLAYER" ] || { bad=$((bad + 1)); note "      round $i: players $(players | tr '\n' ' ')"; }
done
[ $bad = 0 ]; check "H6 $TIMES rounds" $? "$bad went wrong"
sounds; check "H6 it still sounds" $?
sleep 2; fd1=$(find "/proc/$PLAYER/fd" 2>/dev/null | wc -l); rss1=$(awk '/VmRSS/{print $2}' "/proc/$PLAYER/status")
note "      descriptors $fd0 -> $fd1, memory $rss0 -> $rss1 KiB"
m h6-fd && fd1=$((fd1 + 40)); [ $((fd1 - fd0)) -le 2 ]; check "H6 no descriptor stays behind" $? "$fd0 -> $fd1"
m h6-rss && rss1=$((rss1 + 90000)); [ $((rss1 - rss0)) -le 20000 ]; check "H6 the memory does not grow" $? "$rss0 -> $rss1 KiB"

note "== 7: the player is killed"
window; wait_for "Hour 3" 15; m h7-noseek || typeline ":seek 600"; sleep 12
m h7-nokill || kill -9 "$PLAYER"; seen "H7 the window says so" "The player has stopped" 10
m h7-nokey || key Space; sleep 0.5; u=$(( $(now) + 20000 )); while [ -z "$(players)" ] && [ "$(now)" -lt "$u" ]; do sleep 0.1; done
one_player "H7 a key starts it again"; seen "H7 the song is there again" "Hour 3" 10
m h7-twospace && { key Space; sleep 1; }
mp_status | grep -q Playing; [ $? = 1 ]; check "H7 nothing plays by itself after a crash" $? "$(mp_status)"
m h7-nospace || key Space; mp_wait_status Playing 10; check "H7 it plays again" $? "$(mp_status) $(screen | tail -6)"
sleep 1; s=$(prog); [ "${s:-0}" -ge 595 ] && [ "${s:-0}" -le 625 ]; check "H7 from the same place" $? "$s, wanted about 612"

note "== 8: the end"
if m h8-q; then typeline ":q"; else typeline ":qa"; fi; seen "H8 :qa leaves" "left with 0" 10; [ -z "$(players)" ]; check "H8 :qa ended the player" $? "$(players)"
in_profile "$BIN" player --stop | grep -qF "Nothing is playing"; check "H8 --stop with nothing running says so" $?
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; if m h8-q2; then typeline ":q"; else typeline ":headless"; fi; seen "H8 :headless is the same" "still running in the background" 10
if m h8-nostop; then true; else in_profile "$BIN" player --stop; fi | grep -qF "The music has stopped"; check "H8 --stop ends it" $?; [ -z "$(players)" ]; check "H8 nobody is left" $? "$(players)"
[ ! -e "$P/run/chiltuipa/default/player.sock" ]; check "H8 no socket is left" $?
m h8-damage && head -c 4096 /dev/urandom >"$P/data/chilpa/library.db.bad" && cp "$P/data/chilpa/library.db" "$P/data/chilpa/library.db.good" && head -c 20000 /dev/urandom | dd of="$P/data/chilpa/library.db" bs=1 seek=8192 conv=notrunc 2>/dev/null
[ "$(sqlite3 "file:$P/data/chilpa/library.db?mode=ro" 'pragma integrity_check' 2>&1)" = ok ]; check "H8 the library is whole" $?; m h8-damage && cp "$P/data/chilpa/library.db.good" "$P/data/chilpa/library.db"
note "== 9: a player of another build or another major version"
# A player that says it is of another build (CHILPA_DEV=1 allows the pair, as in_profile sets it).
m h9-same || export CHILTUIPA_TEST_BUILD=0.0.1-old
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; typeline ":detach"; seen "H9 the old player runs" "still running in the background" 10
unset CHILTUIPA_TEST_BUILD
OLD=$(players)
window
seen "H9 a window of the same major joins it and says it is of another build" "another build (0.0.1-old)" 15
seen "H9 and names :restart" ":restart" 5
one_player "H9 still one player"
p1=$(mp_position); typeline ":restart"
u=$(( $(now) + 30000 )); while { [ -z "$(players)" ] || [ "$(players)" = "$OLD" ]; } && [ "$(now)" -lt "$u" ]; do sleep 0.2; done
one_player "H9 :restart ended the old player and started a new one"; [ "$(players)" != "$OLD" ]; check "H9 it is another process" $? "$(players)"
mp_wait_status Playing 15; check "H9 it plays again, because it played" $? "$(mp_status)"
p2=$(mp_position); d=$(( (p2 - p1) / 1000000 )); [ "$d" -ge -1 ] && [ "$d" -le 30 ]; check "H9 at the same place" $? "$((p1 / 1000000)) s -> $((p2 / 1000000)) s"
NEW=$(players); typeline ":detach"; wait_for "still running in the background" 10
window; seen "H9 a window of the new player" "Hour" 15; sleep 1
! screen | grep -qF "another build"; check "H9 the new player is of this build" $? "$(screen | grep -F 'another build')"
# Restart of a paused player: it stays paused.
key Space; mp_wait_status Paused 5; typeline ":restart"
u=$(( $(now) + 30000 )); while { [ -z "$(players)" ] || [ "$(players)" = "$NEW" ]; } && [ "$(now)" -lt "$u" ]; do sleep 0.2; done
one_player "H9 a second restart"; sleep 3; [ "$(mp_status)" = Paused ]; check "H9 a restart does not make a paused player play" $? "$(mp_status)"
typeline ":qa"; seen "H9 :qa leaves" "left with 0" 10
in_profile "$BIN" player --stop >/dev/null; sleep 1

# Another major: the question is asked on the plain terminal.
export CHILTUIPA_TEST_PROTOCOL=2.0 CHILTUIPA_TEST_BUILD=9.0.0
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; typeline ":detach"; seen "H9 the player of another major runs" "still running in the background" 10
unset CHILTUIPA_TEST_PROTOCOL CHILTUIPA_TEST_BUILD
OLD=$(players)
window
seen "H9 the window says which version runs" "version 9.0.0 (protocol 2.0)" 15
seen "H9 and asks" "[y/N]" 5
screen | grep -qP '[^\x00-\x7f]' ; [ $? = 1 ]; check "H9 nothing but words on the screen" $? "$(screen | head -8)"
if m h9-yes; then typeline "y"; else typeline "n"; fi; seen "H9 no leaves the music alone" "left with 1" 10
[ "$(players)" = "$OLD" ]; check "H9 the player is the same" $? "$(players)"; mp_status | grep -q Playing; check "H9 and it plays" $? "$(mp_status)"
window; seen "H9 asked again" "[y/N]" 15; if m h9-no; then typeline "n"; else typeline "y"; fi
seen "H9 yes: the window opens on the new player" "Hour" 30
one_player "H9 one player"; [ "$(players)" != "$OLD" ]; check "H9 it is another process" $? "$(players)"
! screen | grep -qF "another build"; check "H9 and of this build" $? "$(screen | grep -F 'another build')"
typeline ":qa"; seen "H9 :qa leaves" "left with 0" 10
[ -z "$(players)" ]; check "H9 nobody is left" $? "$(players)"
[ "$(sqlite3 "file:$P/data/chilpa/library.db?mode=ro" 'pragma integrity_check')" = ok ]; check "H9 the library is whole" $?

note "== 10: the last setting before the end of the player is on the disk"
# A volume set in a window of the player and :qa at once: the new player has it (the player waits for the writer of the settings).
window --output file:capture; wait_for "Hour" 15; sleep 1; typeline ":detach"; seen "H10 the player runs" "in the background" 10
window; wait_for "Hour" 15; sleep 1; m h10-novol || typeline ":vol 20"; typeline ":qa"; seen "H10 :qa leaves" "left with 0" 10
u=$(( $(now) + 10000 )); while [ -n "$(players)" ] && [ "$(now)" -lt "$u" ]; do sleep 0.2; done
[ -z "$(players)" ]; check "H10 the player ended" $? "$(players)"
window --output file:capture; seen "H10 the next player has the volume" "volume 20%" 20
typeline ":qa"; seen "H10 :qa leaves again" "left with 0" 10

note "== 11: a player that hangs (the window asks, a pong takes it away, a window that was stopped itself, yes starts a new player)"
window --output file:capture; wait_for "Hour" 15; sleep 1; typeline ":detach"; seen "H11 the player runs" "in the background" 10
window; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; check "H11 it plays" $? "$(mp_status)"
sleep 3  # the queue is written down
OLDP=$(players); [ -n "$OLDP" ] && [ "$(echo "$OLDP" | wc -l)" = 1 ]; check "H11 one player" $? "$OLDP"
m h11-nostop || kill -STOP "$OLDP"
seen "H11 the window says that the player does not answer" "The player does not answer" 8
seen "H11 and asks" "[y/N]" 2
key n; sleep 1; screen | grep -qF "[y/N]"; [ $? = 1 ]; check "H11 n takes the question away" $? "$(screen | tail -4)"
kill -0 "$OLDP" 2>/dev/null; check "H11 and leaves the player alone" $?
m h11-nocont || kill -CONT "$OLDP"
sleep 3; screen | grep -qF "Hour"; check "H11 the window goes on when the player does" $? "$(screen | tail -4)"
mp_wait_status Playing 8; check "H11 the player answers again (it was not stopped for good)" $? "$(mp_status)"
# A window that was stopped itself for 10 s does not blame the player.
WPID=$(ps -o pid= --ppid "$(T display -p -t chilpa '#{pane_pid}')" | head -1 | tr -d ' ')
if [ -n "$WPID" ]; then kill -STOP "$WPID"; sleep 10; kill -CONT "$WPID"; sleep 1.5; screen | grep -qF "The player does not answer"; [ $? = 1 ]; check "H11 a window that was stopped itself asks nothing" $? "$(screen | tail -4)"; else check "H11 the window process was found" 1 "no pid"; fi
# Yes: a new player, the old one gone, the queue back, nothing plays by itself.
kill -STOP "$OLDP"
seen "H11 asked again" "[y/N]" 12
key y
u=$(( $(now) + 20000 )); while kill -0 "$OLDP" 2>/dev/null && [ "$(now)" -lt "$u" ]; do sleep 0.2; done
! kill -0 "$OLDP" 2>/dev/null; check "H11 y: the old process is gone" $? "$OLDP"
u=$(( $(now) + 20000 )); while [ -z "$(players)" ] && [ "$(now)" -lt "$u" ]; do sleep 0.2; done
one_player "H11 a new player runs"; [ "$(players)" != "$OLDP" ]; check "H11 it is another process" $? "$(players)"
seen "H11 the queue is back" "Hour" 20
sleep 2; mp_status | grep -q Playing; [ $? = 1 ]; check "H11 nothing plays by itself" $? "$(mp_status)"
# A new window beside a stopped player: the same question on the plain terminal.
NEWP=$(players); kill -STOP "$NEWP"; T kill-server 2>/dev/null; sleep 0.3
window; seen "H11 a new window asks on the plain terminal" "The player does not answer" 12
if m h11-yes; then typeline "n"; else typeline "y"; fi
seen "H11 yes: the window opens on a new player" "Hour" 30
[ "$(players)" != "$NEWP" ]; check "H11 the stopped one was replaced" $? "$(players)"
in_profile "$BIN" player --stop >/dev/null 2>&1

note "== 12: the runtime folder goes while the player runs (a logout without lingering)"
# The folder is removed under a player that plays: the player ends by itself and saves, and the next window finds the queue.
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; sleep 3; typeline ":detach"; seen "H12 the player runs" "still running in the background" 10
GONE=$(players); [ -n "$GONE" ]; check "H12 one player" $? "$GONE"
rm -rf "$P/run/chiltuipa"
u=$(( $(now) + 20000 )); while kill -0 "$GONE" 2>/dev/null && [ "$(now)" -lt "$u" ]; do sleep 0.2; done
! kill -0 "$GONE" 2>/dev/null; check "H12 the player ended by itself within 20 s" $? "$GONE"
kill -0 "$GONE" 2>/dev/null && kill -9 "$GONE"  # the one noted above, so that nothing is left behind
window --output file:capture; seen "H12 the queue is back in the next window" "Hour" 20
in_profile "$BIN" player --stop >/dev/null 2>&1

note "== 13: the disk is full while the player has no window"
# A disk that says "no space" for everything under the profile (a library that makes write fail, as a full disk does) and one that does not answer (fsync and rename stand for 30 s).
cat >"$OUT/pressure.c" <<'C'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static int flagged(const char *name) { const char *f = getenv(name); struct stat s; return f && stat(f, &s) == 0; }
static int full(int fd) {
    const char *dir = getenv("FULL_DIR"); char link[64], target[4096]; ssize_t n;
    if (!dir || !flagged("FULL_FLAG")) return 0;
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd); n = readlink(link, target, sizeof target - 1);
    if (n <= 0) return 0;
    target[n] = 0; return strstr(target, dir) != NULL;
}
static void stall(void) { if (flagged("STALL_FLAG")) sleep(30); }
ssize_t write(int fd, const void *b, size_t n) { static ssize_t (*real)(int, const void *, size_t); if (!real) real = dlsym(RTLD_NEXT, "write"); if (full(fd)) { errno = ENOSPC; return -1; } return real(fd, b, n); }
ssize_t pwrite(int fd, const void *b, size_t n, off_t o) { static ssize_t (*real)(int, const void *, size_t, off_t); if (!real) real = dlsym(RTLD_NEXT, "pwrite"); if (full(fd)) { errno = ENOSPC; return -1; } return real(fd, b, n, o); }
ssize_t pwrite64(int fd, const void *b, size_t n, off_t o) { static ssize_t (*real)(int, const void *, size_t, off_t); if (!real) real = dlsym(RTLD_NEXT, "pwrite64"); if (full(fd)) { errno = ENOSPC; return -1; } return real(fd, b, n, o); }
int fsync(int fd) { static int (*real)(int); if (!real) real = dlsym(RTLD_NEXT, "fsync"); stall(); return real(fd); }
int rename(const char *a, const char *b) { static int (*real)(const char *, const char *); if (!real) real = dlsym(RTLD_NEXT, "rename"); stall(); return real(a, b); }
C
if cc -shared -fPIC -o "$OUT/pressure.so" "$OUT/pressure.c" -ldl; then
    export PRESSURE_SO="$OUT/pressure.so" FULL_DIR="$P/data" FULL_FLAG="$OUT/full" STALL_FLAG="$OUT/stall"
    SET=$P/data/chiltuipa/profile/config/chilpa/settings.conf; QUE=$P/data/chilpa/listenlist.json
    cpu() { awk '{print $14 + $15}' "/proc/$1/stat"; }
    window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; check "H13 it plays before the window goes" $? "$(mp_status)"; typeline ":vol 50"; seen "H13 volume is set" "volume 50%" 5; sleep 3; typeline ":detach"; seen "H13 the player runs" "still running in the background" 10
    FP=$(players); [ -n "$FP" ]; check "H13 one player" $? "$FP"
    T kill-server; sleep 1; CAP=$(capture)
    # The same player first on a disk with room (what it costs to play), then on a full one: no more than twice that and a little.
    sleep 5; c0=$(cpu "$FP"); sleep 5; c1=$(cpu "$FP"); room=$((c1 - c0))
    [ -n "${H13_ROOM:-}" ] || touch "$FULL_FLAG"; sleep 1; cp "$SET" "$OUT/settings.13"; cp "$QUE" "$OUT/queue.13"
    c0=$(cpu "$FP"); sleep 5; c1=$(cpu "$FP"); [ $((c1 - c0)) -le $((room * 2 + 30)) ]; check "H13 the player does not spin on a full disk ($((c1 - c0)) ticks in 5 s, $room with room)" $? ""
    # The player starts Paused after a crash (H7), so this section presses Space first; the toggles below are then from Playing. A status is read after it settled (the desktop sees a change up to a second late).
    mp_stays Playing; check "H13 it plays on a disk that is full" $? "$(mp_status)"; sounds; check "H13 the sound file grows" $? "$(mp_status)"
    mpris call "$MP" "$OBJ" org.mpris.MediaPlayer2.Player PlayPause >/dev/null; mp_stays Paused; check "H13 pause goes on working" $? "$(mp_status)"
    mpris call "$MP" "$OBJ" org.mpris.MediaPlayer2.Player PlayPause >/dev/null; mp_stays Playing; check "H13 play goes on working" $? "$(mp_status)"
    sounds; check "H13 the music goes on after play" $? "$(mp_status)"
    # Two Previous then Next: never a Next from the last song, which ends the queue (Stopped, by design).
    for k in Previous Previous Next; do mpris call "$MP" "$OBJ" org.mpris.MediaPlayer2.Player $k >/dev/null; sleep 0.5; done; mp_stays Playing; check "H13 it plays after the skips" $? "$(mp_status)"
    mpris set-property "$MP" "$OBJ" org.mpris.MediaPlayer2.Player Volume d 0.3 >/dev/null; sleep 1
    mp_stays Playing; check "H13 it plays after a volume change" $? "$(mp_status)"
    kill -0 "$FP" 2>/dev/null; check "H13 the player is alive" $? "$FP"
    cmp -s "$SET" "$OUT/settings.13"; check "H13 the settings file is whole and as before" $? "$(head -c 300 "$SET")"
    cmp -s "$QUE" "$OUT/queue.13"; check "H13 the saved queue is whole and as before" $? "$(head -c 300 "$QUE")"
    if command -v sqlite3 >/dev/null; then [ "$(sqlite3 "file:$P/data/chilpa/library.db?mode=ro" "pragma integrity_check" 2>&1)" = ok ]; check "H13 the library is whole" $? ""; else note "see   H13 no sqlite3 here: the library was not checked"; fi
    window; seen "H13 a window says what is wrong" "No space left" 20; seen "H13 and leaves" "left with 1" 10
    one_player "H13 the player is still the only one"
    rm -f "$FULL_FLAG"; window; seen "H13 the window comes back when there is room" "Hour" 20
    seen "H13 and it is the same music" "in the background" 10; sleep 2

    note "== 14: the disk does not answer while the player ends (the hard limit of 4.5 s)"
    touch "$STALL_FLAG"; sleep 1; cp "$SET" "$OUT/settings.14"; cp "$QUE" "$OUT/queue.14"
    typeline ":vol 20"; sleep 0.5; mpris call "$MP" "$OBJ" org.mpris.MediaPlayer2.Player Next >/dev/null; sleep 1
    FP=$(players); [ -n "$FP" ]; check "H14 one player" $? "$FP"
    T kill-server; t0=$(now); kill -TERM "$FP"
    while kill -0 "$FP" 2>/dev/null && [ $(( $(now) - t0 )) -lt 15000 ]; do sleep 0.1; done
    took=$(( $(now) - t0 )); ! kill -0 "$FP" 2>/dev/null; check "H14 the player ended though the disk stood still" $? "still alive after 15 s"
    kill -0 "$FP" 2>/dev/null && kill -9 "$FP"
    [ "$took" -lt 9000 ]; check "H14 within the hard limit ($took ms)" $? "$took ms"
    cmp -s "$SET" "$OUT/settings.14"; check "H14 the settings file was not torn" $? "$(head -c 300 "$SET")"
    cmp -s "$QUE" "$OUT/queue.14"; check "H14 the saved queue was not torn" $? "$(head -c 300 "$QUE")"
    rm -f "$STALL_FLAG"; unset PRESSURE_SO FULL_DIR FULL_FLAG STALL_FLAG
    window; seen "H14 the queue is back in the next window" "Hour" 20; seen "H14 and the volume as it was saved" "volume 50%" 10
    in_profile "$BIN" player --stop >/dev/null 2>&1
else
    check "H13 a C compiler is there for the disk that is full" 1 "cc did not build the library"
fi

note "== 15: media keys ten times, with a player and no window, with a window on the player, and in an ordinary window"
in_profile "$BIN" player --stop >/dev/null 2>&1; sleep 1
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; typeline ":detach"; seen "H15 the player runs" "still running in the background" 10; T kill-server; sleep 1
CAP=$(capture); cycle "H15 no window:"
window; wait_for "Hour" 15; cycle "H15 with a window:"
typeline ":qa"; sleep 2; in_profile "$BIN" player --stop >/dev/null 2>&1; sleep 1
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; CAP=$(capture); cycle "H15 ordinary window:"
typeline ":qa"; sleep 1

note "== 16: :q with the music paused, with nothing playing, and with --keep-playing"
in_profile "$BIN" player --stop >/dev/null 2>&1; sleep 1
# Paused: the window says so and the player stays.
window --output file:capture; wait_for "Hour" 15; sleep 1; key Space; mp_wait_status Playing 10; typeline ":detach"; seen "H16 the player runs" "still running in the background" 10
window; wait_for "Hour" 15; key Space; mp_wait_status Paused 10; typeline ":detach"; seen "H16 paused: the window says that the player waits" "still running in the background, paused" 10
sleep 1; n=$(players | wc -l); [ "$n" = 1 ]; check "H16 paused: the player stays" $? "$n players"
# Nothing plays and the queue is empty (no saved queue; a restored queue starts Paused, which stays): a window that was not
# started to keep playing ends the player with it.
in_profile "$BIN" player --stop >/dev/null 2>&1; sleep 1; rm -f "$P"/data/chilpa/listenlist.json
window --keep-playing; wait_for "Hour" 15; sleep 1; typeline ":q"; sleep 3
n=$(players | wc -l); [ "$n" = 1 ]; check "H16 nothing plays, --keep-playing: the player stays" $? "$n players"
window; wait_for "Hour" 15; typeline ":q"; sleep 3
n=$(players | wc -l); [ "$n" = 0 ]; check "H16 nothing plays, an ordinary window: the player ends with it" $? "$n players"
# :q in a window of the player leaves playing music running; :qa ends the music and the player within 2 seconds.
# The queue is empty here, so a song is started from its record: Space alone would play nothing.
window --output file:capture; wait_for "Hour" 15; key Home Enter; sleep 1; key Enter
mp_wait_status Playing 10; check "H16b music plays before :q" $? "$(mp_status)"; typeline ":q"; sleep 2
n=$(players | wc -l); [ "$n" = 1 ]; check "H16b :q in a window of the player leaves playing music running" $? "$n players"
window; wait_for "Hour" 15; typeline ":qa"; sleep 2
n=$(players | wc -l); [ "$n" = 0 ]; check "H16b :qa in a window of the player ends the player" $? "$n players"
window --keep-playing; wait_for "Hour" 15; key Space
mp_wait_status Playing 10; check "H16c music plays before :q" $? "$(mp_status)"; typeline ":q"; sleep 2
n=$(players | wc -l); [ "$n" = 1 ]; check "H16c --keep-playing: :q leaves the music on" $? "$n players"
in_profile "$BIN" player --stop >/dev/null 2>&1

note "== $PASS good, $FAIL bad"
[ "$FAIL" = 0 ]
