#!/bin/bash
# Helpers for the daily-things test (daily.sh). The program runs in a tmux pane (a pseudo-terminal),
# keys go in, the screen comes out as text; sound goes to Chilpa's file output, never to a device.
# shellcheck disable=SC2155

PASS=0 FAIL=0
note() { printf '%s\n' "$*" | tee -a "$RESULTS/report.txt" >&2; }
# check NAME STATUS(0 = saw it) [DETAIL]: a check passes only when the thing was seen.
check() {
    if [ "$2" = 0 ]; then PASS=$((PASS + 1)); note "ok    $1"
    else FAIL=$((FAIL + 1)); note "FAIL  $1 :: ${3:-}"; fi
}
# Self test of the harness (-m MUTANT): checks named here are expected to go red.
now() { date +%s%3N; }

T() { tmux -S "$SOCK" "$@"; }
screen() { T capture-pane -p -t chilpa 2>/dev/null; }
key() { T send-keys -t chilpa "$@"; }
typeline() { T send-keys -t chilpa -l "$1"; T send-keys -t chilpa Enter; }
# wait_for TEXT [SECONDS]: 0 when the text is on the screen within the time.
wait_for() {
    local until_=$(( $(now) + ${2:-20} * 1000 ))
    while :; do
        screen | grep -qF -- "$1" && return 0
        [ "$(now)" -gt "$until_" ] && return 1
        sleep 0.1
    done
}
wait_gone() { # TEXT [SECONDS]
    local until_=$(( $(now) + ${2:-20} * 1000 ))
    while :; do
        screen | grep -qF -- "$1" || return 0
        [ "$(now)" -gt "$until_" ] && return 1
        sleep 0.1
    done
}
# What the user sees: a check on text. seen NAME TEXT [SECONDS]
seen() { local d; wait_for "$2" "${3:-20}"; local rc=$?; check "$1" $rc "never on the screen: '$2'; screen was:
$(screen | sed 's/^/        | /')"; return $rc; }
not_seen() { # NAME TEXT [SECONDS]: gone from the screen
    wait_gone "$2" "${3:-10}"; local rc=$?; check "$1" $rc "still on the screen: '$2'"; return $rc
}
snap() { screen >"$RESULTS/screen-$1.txt"; }
# The elapsed time of the song on the screen, in seconds ("0:12" or "1:02"), from the progress line.
prog() { screen | grep -Eo '(^| )[0-9]+:[0-9][0-9] [━─╸╺]' | head -1 | awk '{ split($1, a, ":"); print a[1] * 60 + a[2] }'; }
# The title after the play triangle on the screen.
now_playing() { screen | grep -E '^ ?[▶‖] ' | head -1 | sed -E 's/^ ?[▶‖] //; s/  .*//'; }
# clock_moves NAME: the clock of the song moves within 4 s.
clock_moves() {
    local p1 p2 t0=$(now)
    p1=$(prog); sleep 2.2; p2=$(prog)
    [ -n "$p1" ] && [ -n "$p2" ] && [ "$p2" -gt "$p1" ]; check "$1" $? "clock did not move: '$p1' -> '$p2'; screen:
$(screen | sed 's/^/        | /')"
}

# --- a private session bus, for MPRIS ---
bus_start() {
    local out; out=$(dbus-daemon --session --fork --print-address=1 --print-pid=2 2>"$RESULTS/dbus.pid" ) || return 1
    BUS=$out; BUSPID=$(tr -d '\n ' <"$RESULTS/dbus.pid")
}
bus_stop() { [ -n "${BUSPID:-}" ] && kill "$BUSPID" 2>/dev/null; return 0; }
mpris() { # METHOD/PROPERTY helpers
    busctl --address="$BUS" "$@" 2>/dev/null
}
MP=org.mpris.MediaPlayer2.chiltuipa
OBJ=/org/mpris/MediaPlayer2
mp_get() { mpris get-property "$MP" "$OBJ" org.mpris.MediaPlayer2.Player "$1"; }
mp_status() { mp_get PlaybackStatus | sed 's/^s "\(.*\)"$/\1/'; }
mp_volume() { mp_get Volume | awk '{print $2}'; }
mp_position() { mp_get Position | awk '{print $2}'; }
mp_title() { mpris get-property "$MP" "$OBJ" org.mpris.MediaPlayer2.Player Metadata | grep -o 'xesam:title" s "[^"]*"' | sed 's/.*s "//; s/"$//'; }
mp_present() { mpris list --no-pager 2>/dev/null | grep -q "$MP"; }
# mp_wait_status STATUS [SECONDS]
mp_wait_status() {
    local until_=$(( $(now) + ${2:-10} * 1000 ))
    while [ "$(now)" -lt "$until_" ]; do [ "$(mp_status)" = "$1" ] && return 0; sleep 0.2; done; return 1
}

# --- the program in the pane ---
# app_env DIR: the isolated profile and what the program may reach.
start_app() { # PROFILE-DIR [ARGS...]
    local p=$1; shift
    mkdir -p "$p/tmp"
    mkdir -p "$p/config/chiltuipa"; [ -e "$p/config/chiltuipa/config" ] || echo "start = albums" > "$p/config/chiltuipa/config"
    T kill-server 2>/dev/null; sleep 0.5
    T -f /dev/null new-session -d -s chilpa -x "${COLS:-100}" -y "${ROWS:-30}" \
        "echo \$\$ > $p/pid; env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=$BUS CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME=$p/config XDG_DATA_HOME=$p/data XDG_CACHE_HOME=$p/cache XDG_STATE_HOME=$p/state TMPDIR=$p/tmp XDG_RUNTIME_DIR=$p/run $BIN --output file:capture --log $p/log $*; echo left with \$?; sleep 3600"
}

# --- a generated library; never anyone's real music ---
# tone FILE SECONDS FREQ ARTIST ALBUMARTIST ALBUM TITLE TRACK [YEAR] [COMPILATION]
tone() {
    local f=$1 s=$2 hz=$3 ar=$4 aa=$5 al=$6 ti=$7 tr=$8 yr=${9:-2020} comp=${10:-0} ge=${11:-}
    mkdir -p "$(dirname "$f")"
    ffmpeg -v error -y -f lavfi -i "sine=frequency=$hz:duration=$s:sample_rate=44100" -af volume=0.1 -ac 2 \
        -metadata artist="$ar" -metadata album_artist="$aa" -metadata album="$al" -metadata title="$ti" \
        -metadata track="$tr" -metadata date="$yr" -metadata compilation="$comp" ${ge:+-metadata genre="$ge"} "$f"
}
gen_music() { # DIR: two normal albums, one compilation of three artists, one album with a long song
    local d=$1
    [ -e "$d/.done" ] && return 0
    local a="Anna Bell" al="Morning Field"
    tone "$d/$a/$al/01 - Dew.flac" 45 330 "$a" "$a" "$al" "Dew" 1 2020
    tone "$d/$a/$al/02 - Gate.flac" 45 392 "$a" "$a" "$al" "Gate" 2 2020
    tone "$d/$a/$al/03 - Lark.flac" 45 440 "$a" "$a" "$al" "Lark" 3 2020
    local b="Stone Garden" bl="Stones"
    tone "$d/$b/$bl/01 - Moss.flac" 45 262 "$b" "$b" "$bl" "Moss" 1 2023
    tone "$d/$b/$bl/02 - Lantern.flac" 45 294 "$b" "$b" "$bl" "Lantern" 2 2023
    tone "$d/$b/$bl/03 - Rain.flac" 45 349 "$b" "$b" "$bl" "Rain" 3 2023
    local c="Winter Mix"
    tone "$d/Various Artists/$c/01 - Frost.flac" 45 523 "Carl One" "Various Artists" "$c" "Frost" 1 2021 1
    tone "$d/Various Artists/$c/02 - Snowfall.flac" 45 587 "Dora Two" "Various Artists" "$c" "Snowfall" 2 2021 1
    tone "$d/Various Artists/$c/03 - Candle.flac" 45 659 "Edda Three" "Various Artists" "$c" "Candle" 3 2021 1
    touch "$d/.done"
}

# --- a real Navidrome in a container with the generated music ---
ND_IMAGE=${ND_IMAGE:-docker.io/deluan/navidrome@sha256:3df0fca81d2b81d3ccff31ab654dff091f87925aaf88ff1724fc4a6baed2e04f}
ND_USER=daily; ND_PASS=daily-p@ss
nd_up() { # NAME PORT MUSICDIR DATADIR SONGS
    NDNAME=$1 NDPORT=$2
    podman rm -f -t0 "$1" >/dev/null 2>&1
    mkdir -p "$4"
    podman run -d --name "$1" --memory=1g --cpus=1 -p "127.0.0.1:$2:4533" -v "$3":/music:ro,z -v "$4":/data:Z \
        -e ND_LOGLEVEL=info -e ND_SCANSCHEDULE=0 -e ND_ENABLEINSIGHTSCOLLECTOR=false -e ND_ENABLEEXTERNALSERVICES=false "$ND_IMAGE" >/dev/null || return 1
    local i
    for i in $(seq 60); do
        curl -s -m3 -H 'Content-Type: application/json' -d "{\"username\":\"$ND_USER\",\"password\":\"$ND_PASS\"}" "http://127.0.0.1:$2/auth/createAdmin" 2>/dev/null | grep -q subsonicToken && break; sleep 1
    done
    for i in $(seq 90); do
        curl -s -m3 "http://127.0.0.1:$2/rest/getScanStatus.view?u=$ND_USER&p=$ND_PASS&v=1.16.1&c=daily&f=json" | grep -q "\"scanning\":false,\"count\":$5" && return 0; sleep 1
    done
    return 1
}
nd_answers() { curl -s -m 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$NDPORT/ping" | grep -q 200; }
nd_down() { podman rm -f -t0 "$1" >/dev/null 2>&1; }
# The server's music: three loud 120 s songs of about 30 MB each (more than the program buffers at once, so a
# stopped server is felt in the middle of a song) and three short ones.
gen_server_music() { # DIR
    local d=$1 i
    [ -e "$d/.done" ] && return 0
    for i in 1 2 3; do
        mkdir -p "$d/Outage Band/Long Songs" "$d/Outage Band/Short Songs"
        ffmpeg -v error -y -f lavfi -i "anoisesrc=color=pink:duration=120:sample_rate=96000:amplitude=0.3" -ac 2 -sample_fmt s32 \
            -metadata artist="Outage Band" -metadata album_artist="Outage Band" -metadata album="Long Songs" -metadata title="Long $i" -metadata track=$i "$d/Outage Band/Long Songs/0$i - Long $i.flac"
        ffmpeg -v error -y -f lavfi -i "sine=frequency=$((300 + i * 100)):duration=10:sample_rate=44100" -af volume=0.1 -ac 2 \
            -metadata artist="Outage Band" -metadata album_artist="Outage Band" -metadata album="Short Songs" -metadata title="Short $i" -metadata track=$i "$d/Outage Band/Short Songs/0$i - Short $i.flac"
    done
    touch "$d/.done"
}
# slow_link FROMPORT TOPORT: a listener that forwards to the server, answers at about 530 KB/s. Sets LINKPID: ncat
# and its children are a process group of their own (the children keep the listening socket open, so the link is
# only really gone when the whole group is).
slow_link() {
    setsid ncat -lk 127.0.0.1 "$1" --sh-exec "ncat 127.0.0.1 $2 | $HERE/throttle.sh" >/dev/null 2>&1 &
    LINKPID=$!
}
slow_link_stop() { [ -n "${LINKPID:-}" ] && kill -- "-$LINKPID" 2>/dev/null; LINKPID=; }

# known NAME ISSUE STATUS [DETAIL]: a check of a fault that is open (an issue number). It does not fail the run;
# it is shown as "xfail" while red and as "XPASS" when it turns green, so that the marker gets removed.
KNOWN_RED=0 XPASS=0
known() {
    if [ "$3" = 0 ]; then XPASS=$((XPASS + 1)); note "XPASS $1 (known fault $2 seems fixed: remove the marker)"
    else KNOWN_RED=$((KNOWN_RED + 1)); note "xfail $1 (known fault $2) :: ${4:-}"; fi
}
# An asserted observation that may only be recorded, never a pass: the screen at that moment goes into the report.
record() { note "see   $1: $(screen | grep -v '^ *$' | tail -6 | tr -s ' ' | tr '\n' '|' | cut -c1-400)"; }
tmuxvar() { T display -p -t chilpa "#{$1}" 2>/dev/null; }
# The terminal must be as it was found: normal screen, no mouse mode, cursor visible. After the program ended.
terminal_clean() { # NAME
    local alt mouse cur
    alt=$(tmuxvar alternate_on); mouse=$(tmuxvar mouse_any_flag); cur=$(tmuxvar cursor_flag)
    [ "$alt" = 0 ] && [ "$mouse" = 0 ] && [ "$cur" = 1 ]
    check "$1" $? "alternate screen=$alt mouse mode=$mouse cursor shown=$cur (want 0 0 1)"
}
# wait_clock [SECONDS]: until the clock of the song shows at least 0:01.
wait_clock() {
    local until_=$(( $(now) + ${1:-20} * 1000 )) p
    while [ "$(now)" -lt "$until_" ]; do p=$(prog); [ -n "$p" ] && [ "$p" -ge 1 ] && return 0; sleep 0.2; done; return 1
}
