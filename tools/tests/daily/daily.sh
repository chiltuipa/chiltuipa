#!/bin/bash
# The daily things in the real program, and a music server that goes away and comes back (#156, #10).
#
#   tools/tests/daily/daily.sh -b /path/to/chiltuipa [-a /path/to/add_server] [-o OUTDIR] [-p A|B|C|D|E|ABCDE] [-m MUTANT]
#
# -b  the program under test: a build, or the one installed by a package (/usr/bin/chiltuipa).
# -a  `add_server` (cargo build --release -p chiltuipa --example add_server; a helper for part B, which wants the
#     server there from the start; part C adds one on the page). Default: next to the program as examples/add_server, or in PATH.
# -p  A: the daily things (about 6 minutes). B: the server that goes away and comes back (about 5 minutes,
#     needs podman and the public Navidrome image). C: files from
#     outside, silent tracks, the information page, a server added on its page (about 3 minutes, needs podman).
#     D: Song Swarm (1 minute). E: the sleep timer, the folders of the library (3 minutes). Default ABCDE.
# -m  a mutant, to see a check go red when the thing is broken (see MUTANTS below); the run then only says
#     whether the named check turned red.
# Needs: tmux, ffmpeg, dbus-daemon, busctl, podman and ncat (B). No sound goes to a device (Chilpa's file output),
# the library is generated, the profile is a private folder, the session bus is private. Output: OUTDIR/report.txt.
# Exit: 0 when no check is red (known faults, "xfail", do not count); 1 otherwise.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); export HERE
BIN=; ADD=; OUT=; PARTS=ABCDE; MUTANT=
while getopts b:a:o:p:m: o; do case $o in b) BIN=$OPTARG;; a) ADD=$OPTARG;; o) OUT=$OPTARG;; p) PARTS=$OPTARG;; m) MUTANT=$OPTARG;; *) exit 2;; esac; done
[ -n "$BIN" ] && [ -x "$BIN" ] || { echo "-b PROGRAM is needed" >&2; exit 2; }
BIN=$(readlink -f "$BIN")
[ -n "$ADD" ] || for c in "$(dirname "$BIN")/examples/add_server" "$(command -v add_server)"; do [ -x "$c" ] && ADD=$c && break; done
OUT=${OUT:-$(mktemp -d /var/tmp/chiltuipa-daily-XXXXXX)}; mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd); RESULTS=$OUT
SOCK=$OUT/tmux.sock; : >"$OUT/report.txt"
# shellcheck source=lib.sh
. "$HERE/lib.sh"
export LC_ALL=C.UTF-8
note "program: $BIN ($("$BIN" --version 2>&1 | head -1)); output: $OUT; mutant: ${MUTANT:-none}"
NOTED_PIDS=()
cleanup() {
    T kill-server 2>/dev/null
    slow_link_stop
    [ -n "${NDNAME:-}" ] && nd_down "$NDNAME"
    bus_stop
}
trap cleanup EXIT
bus_start || { echo "no private session bus" >&2; exit 2; }
note "private session bus: $BUS"
MUSIC=$OUT/music
gen_music "$MUSIC" || { echo "cannot generate music" >&2; exit 2; }
# MUTANTS: lantern-missing (the searched song is not in the library), no-resume (the saved place is deleted
# before the second start), server-stays (the server is not stopped), no-program (a program that does nothing),
# other-genres (no two songs of part D share a genre, a year or an artist).
[ "$MUTANT" = lantern-missing ] && rm -f "$MUSIC/Stone Garden/Stones/02 - Lantern.flac"
[ "$MUTANT" = no-program ] && BIN=/bin/true

part_a() {
    local A=$OUT/a P1 P2 pos_before v
    note "== A: the daily things"
    # --- an empty profile ---
    COLS=100 ROWS=30 start_app "$A"
    seen "A1 empty profile starts and says there is no music" "No music yet" 20
    mp_present; check "A1 MPRIS name is on the private bus" $? "$MP not on the bus"
    # --- add a folder ---
    typeline ":add $MUSIC"
    seen "A2 album 1 listed after adding the folder" "Morning Field  Anna Bell" 30
    seen "A2 album 2 listed" "Stones  Stone Garden" 10
    seen "A2 compilation is ONE album, with the album artist" "Winter Mix  Various Artists" 10
    n=$(screen | grep -cE '^ +(Morning Field|Stones|Winter Mix)  ')
    [ "$n" = 3 ]; check "A2 exactly three albums, the compilation not split by artist" $? "$n album rows"
    seen "A2 the reading says it finished" "Finished reading" 30
    # --- an album with several artists ---
    key Down Down Enter
    seen "A3 compilation opens as one album page with its three songs" "3  Candle" 10
    wait_for "Carl One" 1; check "A3 the album page shows each song's own artist" $? "page rows show titles only, no artist"
    key Enter
    seen "A3 song 1 plays with its own artist, not the album artist" "Carl One · Winter Mix" 20
    key C-Right
    seen "A3 song 2 plays with its own artist" "Dora Two · Winter Mix" 10
    key C-Right
    seen "A3 song 3 plays with its own artist" "Edda Three · Winter Mix" 10
    key Space; sleep 0.3
    key Escape; sleep 0.4
    # --- search, play ---
    key "/"; typeline "Lantern"
    seen "A4 search finds the song" "Lantern  Stone Garden" 10
    key Down Down Enter
    seen "A4 the song plays (title on the play line)" "▶ Lantern" 20
    clock_moves "A4 the clock of the song moves"
    [ "$(mp_status)" = Playing ]; check "A4 MPRIS says Playing" $? "status '$(mp_status)'"
    [ "$(mp_title)" = Lantern ]; check "A4 MPRIS has the title" $? "title '$(mp_title)'"
    # --- pause ---
    key Space
    seen "A5 pause shows the pause mark" "‖ Lantern" 5
    mp_wait_status Paused 5; check "A5 MPRIS says Paused" $? "status '$(mp_status)'"
    P1=$(prog); sleep 2.5; P2=$(prog)
    [ -n "$P1" ] && [ "$P1" = "$P2" ]; check "A5 the clock stands still while paused" $? "$P1 -> $P2"
    key Space
    seen "A5 play again shows the play mark" "▶ Lantern" 5
    mp_wait_status Playing 5; check "A5 MPRIS says Playing again" $? "status '$(mp_status)'"
    # --- an album: next, previous, seek ---
    key Escape; sleep 0.4; key Escape; sleep 0.4
    key Home Enter; sleep 0.8; key Enter
    seen "A6 an album plays from its first song" "▶ Dew" 20
    seen "A6 the position in the queue is shown" "1/3" 5
    key C-Right
    seen "A6 next goes to the second song" "▶ Gate" 10
    seen "A6 and the queue position moves" "2/3" 5
    [ "$(mp_title)" = Gate ]; check "A6 MPRIS follows to the second song" $? "title '$(mp_title)'"
    sleep 5.5; key p; sleep 1
    pos=$(( $(mp_position) / 1000000 ))
    [ "$(mp_title)" = Gate ] && [ "$pos" -lt 3 ]; check "A6 previous, late in a song, starts the same song again" $? "title '$(mp_title)' at ${pos}s"
    key p
    seen "A6 previous, right at the start, goes to the first song" "▶ Dew" 10
    [ "$(mp_title)" = Dew ]; check "A6 MPRIS follows back" $? "title '$(mp_title)'"
    typeline ":seek 30"
    sleep 1.2; pos=$(( $(mp_position) / 1000000 ))
    [ "$pos" -ge 30 ] && [ "$pos" -le 34 ]; check "A7 seek to 0:30 (MPRIS position)" $? "position ${pos}s"
    p=$(prog); [ -n "$p" ] && [ "$p" -ge 30 ] && [ "$p" -le 34 ]; check "A7 seek to 0:30 (the clock on the screen)" $? "clock '$p'"
    # --- volume ---
    typeline ":vol 40"
    seen "A8 volume 40% on the screen" "volume 40%" 5
    sleep 0.5; v=$(mp_volume); [ "$v" = 0.4 ]; check "A8 MPRIS volume 0.4" $? "volume '$v'"
    key K; seen "A8 louder with K" "volume 45%" 5
    key J; seen "A8 softer with J" "volume 40%" 5
    key m; seen "A8 mute is shown" "muted" 5
    key m; seen "A8 unmute is shown" "volume 40%" 5
    # --- queue: add, look, clear ---
    key Escape; sleep 0.5; key Escape; sleep 0.5
    key Down a
    seen "A9 add to the queue says what was added" "Added to the queue" 5
    key q
    seen "A9 the queue view shows what is up next" "Up next" 5
    seen "A9 the queue view shows the added songs" "Rain" 5
    seen "A9 the queue view shows the song that plays" "Now playing" 5
    snap queue-before-clear
    typeline ":queue clear"
    sleep 1
    not_seen "A9 the queue is empty after clear (added songs gone)" "Rain" 5
    not_seen "A9 and the song that was up next is gone" "Moss" 3
    record "after :queue clear"
    screen | grep -q "No music yet"; check "A9 an empty queue does not tell the user to add music to the library" $((1 - $?)) "the queue page says 'No music yet. Type :add ~/Music'"
    key Escape; sleep 0.4
    # --- stars ---
    key "/"; typeline "Lantern"; sleep 1
    key Down Down Enter
    seen "A10 Lantern plays again" "▶ Lantern" 20
    key "*"
    seen "A10 the star prompt asks" "0 to 5 stars" 5
    key 4
    seen "A10 the stars are confirmed" "4 stars: Lantern" 5
    seen "A10 the row shows the stars" "4★" 5
    # --- quit in the middle of a song ---
    typeline ":seek 20"; sleep 1.5
    pos_before=$(( $(mp_position) / 1000000 ))
    [ "$pos_before" -ge 20 ] && [ "$pos_before" -le 25 ]; check "A11 in the middle of a song before quitting" $? "position ${pos_before}s"
    typeline ":q"
    seen "A11 the program leaves with exit code 0" "left with 0" 10
    terminal_clean "A11 the terminal is clean after quitting (normal screen, no mouse mode, cursor back)"
    sleep 0.5; mp_present; [ $? != 0 ]; check "A11 the MPRIS name is gone after quitting" $? "$MP still on the bus"
    not_seen "A11 no half-drawn program is left on the screen" "Chiltuipa" 2
    [ "$MUTANT" = no-resume ] && rm -f "$A/data/chilpa/listenlist.json"
    # --- come back to the same place ---
    start_app "$A"
    seen "A12 comes back with the same song, paused" "‖ Lantern" 20
    ! screen | grep -q "New in "; check "A12 the second start of the same version does not say what is new in it" $? "$(screen | grep "New in " | tr -s ' ')"
    p=$(prog); [ -n "$p" ] && [ "$p" -ge $((pos_before - 2)) ] && [ "$p" -le $((pos_before + 3)) ]; check "A12 at the same place (was ${pos_before}s)" $? "clock '$p'"
    seen "A12 the stars are still there" "4 stars" 5
    mp_wait_status Paused 5; check "A12 MPRIS says Paused at the same song" $? "status '$(mp_status)'"
    screen | grep -q "volume 40%"; check "A12 the volume is the one the user left (40%) after the restart" $? "the line says: $(screen | grep -oE 'volume [0-9]+%' | head -1)"
    key Space
    seen "A12 it plays on from there" "▶ Lantern" 5
    clock_moves "A12 the clock moves on"
    p2=$(prog); [ "$p2" -ge "$p" ]; check "A12 and not from the start" $? "from $p to $p2"
    # --- a second start while the first one runs ---
    local S1=$SOCK; SOCK=$OUT/tmux2.sock
    start_app "$A" 
    seen "A13 the second start says it is already running" "already running" 15
    seen "A13 and it ends with a failure code, without damage" "left with 1" 10
    T kill-server 2>/dev/null; SOCK=$S1
    key "?"; seen "A13 the first program still answers keys" "Keyboard Shortcuts" 5
    key Escape; sleep 0.3
    clock_moves "A13 and still plays"
    # --- quit with a key, then Ctrl+C twice ---
    key C-q
    seen "A14 Ctrl+Q leaves with exit code 0" "left with 0" 10
    terminal_clean "A14 the terminal is clean after Ctrl+Q"
    start_app "$A"; seen "A14 starts again" "Albums" 20; sleep 1
    key C-c; sleep 0.5; key C-c
    seen "A14 Ctrl+C twice leaves" "left with" 10
    terminal_clean "A14 the terminal is clean after Ctrl+C twice"
    T kill-server 2>/dev/null
    # the sound went to the file, as chosen
    [ -s "$A/tmp/chilpa-capture.raw" ]; check "A15 the sound went to the file output (nothing to a device)" $? "no capture file"
}

part_b() {
    local B=$OUT/b N=ctp-daily-nd-$$ PORT LINK
    note "== B: a music server that goes away and comes back"
    [ -x "${ADD:-}" ] || { check "B0 add_server helper present" 1 "give -a"; return; }
    command -v podman >/dev/null && command -v ncat >/dev/null || { check "B0 podman and ncat present" 1 "missing"; return; }
    PORT=$((20000 + $$ % 20000)); LINK=$((PORT + 1))
    gen_server_music "$OUT/music-b" || { check "B0 server music generated" 1 ""; return; }
    nd_up "$N" "$PORT" "$OUT/music-b" "$OUT/nd-data" 6; check "B0 a real Navidrome ($ND_IMAGE) is up with 6 generated songs" $? "did not come up"
    slow_link "$LINK" "$PORT"; sleep 0.5
    # The server is added once, as desktop Chilpa would , before the program starts. The link has no rate limit
    # for the small answers of the sync, and the songs come at about 530 KB/s.
    rm -rf "$B"; mkdir -p "$B"
    env DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME="$B/config" XDG_DATA_HOME="$B/data" XDG_CACHE_HOME="$B/cache" \
        XDG_STATE_HOME="$B/state" XDG_RUNTIME_DIR="$B/run" "$ADD" "http://127.0.0.1:$LINK" "$ND_USER" "$ND_PASS" "Daily Navidrome" >"$OUT/add_server.log" 2>&1
    check "B0 the server is in the profile and its 6 songs are synced" $? "$(tail -2 "$OUT/add_server.log")"
    # No Secret Service on this bus: the passwords are kept by Chilpa itself. A private bus with no service for them waits two minutes.
    local BUS_KEEP=$BUS; BUS=unix:path=/dev/null
    start_app "$B" --add "$MUSIC"
    seen "B1 the server's album is listed" "Long Songs" 40
    seen "B1 and the local music is listed next to it" "Morning Field" 10
    # --- play from the server ---
    key "/"; typeline "Long 1"; sleep 1; key Down Down Enter
    t_enter=$(now)
    seen "B2 a song from the server plays" "▶ Long 1" 40
    wait_clock 60
    note "see   B2 seconds from Enter to the first second played: $(( ($(now) - t_enter) / 1000 ))"
    clock_moves "B2 and its clock moves"
    sleep 6
    # --- the server goes away in the middle of the song ---
    if [ "$MUTANT" != server-stays ]; then podman stop -t0 "$N" >/dev/null 2>&1; slow_link_stop; fi
    t_stop=$(now)
    # The song was not all downloaded. What does the user see as the data runs out, with no key pressed?
    : >"$OUT/b3-samples.txt"; last=-1; same=0; stalled=no
    for i in $(seq 40); do
        sleep 3; c=$(prog)
        echo "t=$((i * 3))s clock=$c :: $(screen | grep -v '^ *$' | tail -4 | head -3 | tr -s ' ' | tr '\n' '|')" >>"$OUT/b3-samples.txt"
        if [ "$c" = "$last" ]; then same=$((same + 1)); else same=0; fi; last=$c
        [ "$same" -ge 2 ] && { stalled=yes; break; }
        screen | grep -qE '▶ *$|Nothing playing' && { stalled=yes; break; }
    done
    note "see   B3 the song's data ran out ($stalled) $(( ($(now) - t_stop) / 1000 )) s after the server was stopped; last screen: $(tail -1 "$OUT/b3-samples.txt" | cut -c1-300)"
    snap B3-after-stop
    [ "$stalled" = yes ] && screen | grep -q 'Nothing playing'; check "B3 the song ends cleanly when the server is gone (no hang: 'Nothing playing' within 2 minutes)" $? "stalled=$stalled; last: $(tail -1 "$OUT/b3-samples.txt" | cut -c1-300)"
    screen | grep -qiE 'Daily Navidrome'
    check "B3 when the song stops because the server went away, the screen names the server" $? "it says: $(screen | grep -E 'Skipped|unavailable' | head -1 | tr -s ' ')"
    key "?"; seen "B3 the program is not stuck: keys still answer" "Keyboard Shortcuts" 5; key Escape; sleep 0.3
    # The user tries another song from the server.
    key Escape; sleep 0.3; key Escape; sleep 0.3
    key "/"; typeline "Long 2"; sleep 1; key Down Down Enter
    wait_for "Daily Navidrome does not accept a connection" 15; check "B3 trying a server song after the cut-off says which server does not accept a connection" $? "no notice; the line says: $(screen | grep -E 'Skipped|Checking' | head -1 | tr -s ' ')"
    snap B3-notice
    # --- go on with local music ---
    key Escape; sleep 0.3; key Escape; sleep 0.3
    key "/"; typeline "Dew"; sleep 1; key Down Down Enter
    seen "B4 local music plays while the server is away" "▶ Dew" 20
    wait_clock 20; clock_moves "B4 and its clock moves"
    # --- the server comes back ---
    podman start "$N" >/dev/null 2>&1
    slow_link "$LINK" "$PORT"
    until_=$(( $(now) + 60000 ))
    while [ "$(now)" -lt "$until_" ]; do nd_answers && break; sleep 0.5; done
    curl -s -m 2 -o /dev/null "http://127.0.0.1:$LINK/ping"; check "B5 the server answers again" $? "no answer after start"
    t_back=$(now)
    key Escape; sleep 0.3; key Escape; sleep 0.3
    key "/"; typeline "Short 1"; sleep 1; key Down Down Enter
    wait_for "▶ Short 1" 20; rc=$?
    check "B5 the first Enter after the server is back plays from it, program not restarted" $rc "never within 20 s: $(screen | tail -5 | head -2 | tr -s ' ' | tr '\n' '|')"
    note "see   B5 seconds from 'server answers' to the first Enter playing: $(( ($(now) - t_back) / 1000 )) (rc=$rc)"
    if [ $rc != 0 ]; then
        # as long as it takes: Enter again every few seconds, never restarting the program
        until_=$(( $(now) + 150000 )); rc2=1
        while [ "$(now)" -lt "$until_" ]; do key Enter; wait_for "▶ Short 1" 8 && { rc2=0; break; }; done
        check "B5 plays from the server again without restarting the program (within 150 s of Enters)" $rc2 "after $(( ($(now) - t_back) / 1000 )) s still not: $(screen | tail -5 | head -2 | tr -s ' ' | tr '\n' '|')"
        note "see   B5 seconds from 'server answers' to the song playing: $(( ($(now) - t_back) / 1000 ))"
    fi
    wait_clock 20; clock_moves "B5 and its clock moves"
    key C-q; seen "B6 quit leaves with exit code 0" "left with 0" 10
    terminal_clean "B6 the terminal is clean after quitting"
    BUS=$BUS_KEEP
    slow_link_stop; nd_down "$N"; NDNAME=
}

# The pages and commands of the second release: a file opened from outside, silent tracks, the information page, and a
# server added on the servers page itself, with its playlist.
part_c() {
    local C=$OUT/c M=$OUT/music-c N=ctp-daily-nc-$$ PORT i id
    note "== C: files from outside, silent tracks, information, music servers"
    rm -rf "$M"; mkdir -p "$M"; cp -r "$MUSIC/Anna Bell" "$MUSIC/Stone Garden" "$M/"
    tone "$M/Hidden/Long Wait/01 - Door.flac" 12 330 "Hidden" "Hidden" "Long Wait" "Door" 1
    for i in 2 3 4 5; do tone "$M/Hidden/Long Wait/0$i - silence.flac" 4 20 "Hidden" "Hidden" "Long Wait" "[silence]" "$i"; done
    tone "$M/Hidden/Long Wait/06 - Attic.flac" 12 440 "Hidden" "Hidden" "Long Wait" "Attic" 6
    find "$M" -type f -exec sha256sum {} + | sort -k2 >"$OUT/c-before.txt"
    # --- a file on the command line, with an empty library ---
    # No Secret Service on this bus: Chilpa keeps the password itself. A bus with no service for it waits two minutes.
    local BUS_KEEP=$BUS; BUS=unix:path=/dev/null
    COLS=110 start_app "$C" "'$M/Anna Bell/Morning Field/02 - Gate.flac'"
    seen "C1 a file given on the command line is opened, not added" "Opened Gate, one track" 20
    key Enter; seen "C1 and plays" "▶ Gate" 15
    key "*" 3; seen "C1 it takes no stars, and says why" "Only tracks in the library can be rated" 5
    key P; seen "C1 it goes into no playlist, and says why" "Only tracks in the library can be added to a playlist" 5
    typeline ":open $M/nowhere"; seen "C2 a missing path is a sentence" "That file or folder is not there" 5
    key Escape; sleep 0.4
    typeline ":open $M/Stone Garden/Stones"; seen "C2 a folder opens with its tracks" "Opened Stones, 3 tracks" 10
    # --- silent tracks ---
    typeline ":add $M/Hidden"; seen "C3 the folder is read" "Finished reading" 30
    key "/"; typeline "Long Wait"; sleep 1; key Enter
    seen "C3 four silent tracks are one line" "4 silent tracks" 10
    typeline ":skipsilent on"; seen "C3 leaving them out is said" "Runs of silent tracks are left out of playback" 5
    key Home Enter; seen "C3 the first track plays" "▶ Door" 15
    key C-Right; seen "C3 the next track is the hidden song" "▶ Attic" 10
    key Space
    # --- information ---
    key Home; typeline ":info"; seen "C4 the information page opens" "Track and album information" 5
    for _ in $(seq 50); do screen | grep -qE "Title +Door" && break; sleep 0.2; done
    screen | grep -qE "Title +Door"; check "C4 with the tags of the track under the cursor" $? "no title row"
    key Escape; not_seen "C4 Escape closes it" "Track and album information" 5
    # --- a music server, added on its page ---
    command -v podman >/dev/null || { check "C5 podman present" 1 "missing"; BUS=$BUS_KEEP; return; }
    PORT=$((20000 + ($$ + 7) % 20000))
    nd_up "$N" "$PORT" "$MUSIC" "$OUT/nd-data-c" 9; check "C5 a real Navidrome is up with 9 generated songs" $? "did not come up"
    local ask="http://127.0.0.1:$PORT/rest" who="u=$ND_USER&p=$ND_PASS&v=1.16.1&c=daily&f=json"
    id=$(curl -s "$ask/search3.view?$who&query=Lantern" | grep -o '"song":\[{"id":"[^"]*"' | sed 's/.*"id":"//; s/"//')
    curl -s "$ask/createPlaylist.view?$who&name=Server%20Mix&songId=$id" | grep -q '"status":"ok"'; check "C5 the server has a playlist" $? "song '$id'"
    typeline ":servers"; seen "C5 the servers page says how to add one" "No servers yet. Press a to add one." 5
    key a 1; seen "C5 it asks for the address" "Address of the server:" 5
    T send-keys -t chilpa -l "http://127.0.0.1:$PORT"; key Enter
    seen "C5 then for the user" "User:" 20
    T send-keys -t chilpa -l "$ND_USER"; key Tab
    # The @ as terminals report it that take AltGr for Ctrl+Alt.
    T send-keys -t chilpa -l "${ND_PASS%@*}"; T send-keys -t chilpa -l "$(printf '\033[64;7u')"; T send-keys -t chilpa -l "${ND_PASS#*@}"; sleep 0.5
    screen | grep -qF "$ND_PASS"; [ $? = 1 ]; check "C5 the password is not on the screen" $? "it is"
    seen "C5 but as dots" "••••" 3
    key Enter; seen "C5 then for the libraries" "[x] " 30
    key Enter; seen "C5 the server is added" "Added" 60
    seen "C5 and its songs are counted when they are synced" "9 tracks in" 90
    grep -rlF "$ND_PASS" "$C" 2>/dev/null | grep -q .; [ $? = 1 ]; check "C5 the password is in no file of the profile" $? "$(grep -rlF "$ND_PASS" "$C" | head -3)"
    key x; seen "C6 removing asks first" "These leave the library" 5
    key n; seen "C6 no keeps the server" "Kept" 5
    key Escape; sleep 0.4
    typeline ":playlists"; seen "C7 the playlist of the server is listed" "Server Mix" 20
    key Home Enter; seen "C7 and opens" "Lantern" 10
    typeline ":playlist play"; seen "C7 and plays from the server" "▶ Lantern" 40
    key D; seen "C7 deleting it asks and names the place" "y deletes it there" 5
    key n; seen "C7 no keeps it" "Kept Server Mix" 5
    key C-q; seen "C8 quit leaves with exit code 0" "left with 0" 10
    terminal_clean "C8 the terminal is clean after quitting"
    find "$M" -type f -exec sha256sum {} + | sort -k2 | cmp -s - "$OUT/c-before.txt"; check "C8 no music file was changed" $? "the sums differ"
    BUS=$BUS_KEEP
    nd_down "$N"; NDNAME=
}

# Song Swarm: a list from one song, played, another one, saved, and there again after a new start.
part_d() {
    local D=$OUT/d M=$OUT/music-d i g
    note "== D: Song Swarm"
    rm -rf "$M"; mkdir -p "$M"
    for i in 1 2 3 4 5 6 7 8; do
        g=Jazz; [ "$MUTANT" = other-genres ] && g="Style $i"
        tone "$M/Band $i/Blue $i/01 - Harbor $i.flac" 45 $((300 + i * 20)) "Band $i" "Band $i" "Blue $i" "Harbor $i" 1 $((1940 + i * 9)) 0 "$g"
        tone "$M/Crew $i/Iron $i/01 - Anvil $i.flac" 45 $((500 + i * 20)) "Crew $i" "Crew $i" "Iron $i" "Anvil $i" 1 $((1945 + i * 9)) 0 "Metal $i"
    done
    COLS=110 start_app "$D"
    typeline ":add $M"; seen "D1 the folder is read" "Blue 8" 30
    key "/"; typeline "Harbor 3"; sleep 1
    key R; seen "D1 R lists songs that fit" "Song Swarm · Songs that fit Harbor 3" 20
    seen "D1 the song it started from is first" "Harbor 3  Band 3 · The song you started from" 5
    screen | grep -qE 'Harbor [124-8]  Band [124-8] · Same genre \(Jazz\)'; check "D1 a song of its style, with artist and reason" $? "$(screen | head -12)"
    screen | grep -q "Anvil"; check "D1 none of another style" $((1 - $?)) "$(screen | head -12)"
    snap d1
    key j Enter; seen "D2 Enter plays from the row" "▶ Harbor" 15
    typeline ":swarm 4"; seen "D3 :swarm 4 makes a list of four" "4 songs" 10
    key X; seen "D3 X makes another one" "Another list from the same song" 10
    key W; seen "D4 W proposes a name" "Like Harbor" 10
    key Enter; seen "D4 and saves the list" "tracks to Like Harbor" 10
    typeline ":swarm on"; seen "D5 infinite play is switched on" "Infinite play is on: chiltuipa adds songs" 10
    key C-q; seen "D5 quit leaves with exit code 0" "left with 0" 10
    COLS=110 start_app "$D"; seen "D5 started again" "Blue 1" 20
    typeline ":playlists"; seen "D5 the playlist is still there" "Like Harbor" 10
    # The switch is kept: the key turns it off now, and not on.
    key Escape; key "/"; typeline "Harbor 3"; sleep 1; key R; seen "D5 the page again" "Songs that fit Harbor 3" 20
    key E; seen "D5 infinite play was still on, E switches it off" "Infinite play is off" 10
    key C-q; seen "D5 quit leaves with exit code 0 again" "left with 0" 10
    terminal_clean "D5 the terminal is clean after quitting"
}

# The sleep timer: it stops what plays at its time, also what was started after the queue was emptied. One minute is the shortest.
part_e() {
    local D=$OUT/e
    note "== E: sleep timer, folders of the library"
    COLS=110 start_app "$D"
    typeline ":add $MUSIC"; seen "E1 the folder is read" "Finished reading" 30
    key r; seen "E1 the queue repeats" "repeat all" 5
    key Home Enter; sleep 1; key Enter; seen "E1 a song plays" "▶ " 20
    typeline ":sleep 1"; seen "E2 the timer shows beside the volume" "sleep 1 min left" 5
    typeline ":queue clear"; seen "E2 the queue is emptied" "Nothing playing" 5; key Escape; sleep 0.4; key Home Enter; sleep 1; key Enter; sleep 2; clock_moves "E2 and plays"
    seen "E2 and the timer is still there" "sleep 1 min left" 3
    seen "E3 the timer ends by itself and says so" "Sleep timer ended, playback stopped" 75
    seen "E3 nothing plays any more" "■ " 3
    not_seen "E3 the timer is gone from the line" "min left" 3
    # --- the folders of the library ---
    find "$MUSIC" -type f -exec sha256sum {} + | sort -k2 >"$OUT/e-before.txt"
    mkdir -p "$OUT/music-e"; tone "$OUT/music-e/New/One/01 - Fern.flac" 12 330 "New" "New" "One" "Fern" 1
    key T; seen "E4 the folders page opens" "Library folders" 5
    key a; T send-keys -t chilpa -l "$OUT/music-e"; key Enter; seen "E4 a folder is added from inside the program" "Finished reading" 30
    seen "E4 and is on the list" "music-e · 1 track" 5
    key Home; for _ in 1 2 3 4; do screen | grep -q '^ *> music-e' && break; key j; done
    key Enter Enter Enter; seen "E5 its song is found by looking through it" "> Fern" 5
    key Enter; seen "E5 and plays" "▶ Fern" 15; key Space
    key Left Left Left; key d; seen "E6 taking it out asks" "Take this folder out of the library?" 5
    key n; seen "E6 no keeps it" "Kept" 5
    key d; seen "E6 it asks again" "Take this folder out of the library?" 5
    key y; seen "E6 yes takes it out" "Out of the library" 5
    not_seen "E6 and it is off the list" "music-e · 1 track" 5
    [ -s "$OUT/music-e/New/One/01 - Fern.flac" ]; check "E6 its file is still there" $? "gone"
    find "$MUSIC" -type f -exec sha256sum {} + | sort -k2 | cmp -s - "$OUT/e-before.txt"; check "E6 no music file was changed" $? "the sums differ"
    key Escape
    key C-q; seen "E7 the program was still open and quits" "left with 0" 10
}

case $PARTS in *A*) part_a;; esac
case $PARTS in *B*) part_b;; esac
case $PARTS in *C*) part_c;; esac
case $PARTS in *D*) part_d;; esac
case $PARTS in *E*) part_e;; esac
note "== result: $PASS ok, $FAIL red, $KNOWN_RED known (xfail), $XPASS unexpectedly green (XPASS)"
if [ -n "$MUTANT" ]; then
    case $MUTANT in
        lantern-missing) want="A4 search finds the song";;
        no-resume) want="A12 comes back with the same song, paused";;
        server-stays) want="B3 the song ends cleanly when the server is gone (no hang: 'Nothing playing' within 2 minutes)";;
        other-genres) want="D1 a song of its style, with artist and reason";;
        no-program) want="A1 empty profile starts and says there is no music";;
        *) echo "unknown mutant" >&2; exit 2;;
    esac
    if grep -q "^FAIL  $want" "$OUT/report.txt"; then note "MUTANT $MUTANT: the check '$want' turned red, as it must"; exit 0
    else note "MUTANT $MUTANT: the check '$want' stayed green: it does not see the thing"; exit 1; fi
fi
[ "$FAIL" = 0 ]
