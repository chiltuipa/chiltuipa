#!/bin/bash
# Proof of the Flatpak in a fresh Fedora container, driven from outside:
# a terminal multiplexer on the host shows `podman exec -it`, because a
# terminal multiplexer inside the container breaks Flatpak's terminal input.
#   packaging/prove-flatpak.sh
# Needs tmux on the host, the bundle and the library from packaging/build.sh.
set -uo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
work=${WORK:-$repo/build}
image=${1:-registry.fedoraproject.org/fedora:45}
name=chiltuipa-flatpak-proof
id=io.github.chiltuipa.Chiltuipa
. "$repo/packaging/version.sh"
bundle=$FLATPAK_FILE
root=/mnt/proofroot
fail=0
say() { printf '\n== %s\n' "$*"; }
ok() { printf 'PASS: %s\n' "$*"; }
bad() { printf 'FAIL: %s\n' "$*"; fail=1; }
X() { podman exec "$name" sh -c "$1"; }
podman rm -f "$name" >/dev/null 2>&1
podman run -d --name "$name" --memory="${MEMORY:-8g}" --cpus="${CPUS:-8}" --security-opt label=disable --security-opt seccomp=unconfined \
    --security-opt unmask=ALL --cap-add=SYS_ADMIN --cap-add=NET_ADMIN --device /dev/fuse \
    -v "$work/out:/pkg:ro" -v "$work/out/library:/library:ro" "$image" sleep 3000 >/dev/null
trap 'podman rm -f "$name" >/dev/null 2>&1; tmux -L fpproof kill-server 2>/dev/null' EXIT

say "system"; X '. /etc/os-release; echo $PRETTY_NAME; ldd --version | head -1'
say "tools for the test (flatpak)"
X 'dnf -y -q install flatpak diffutils nmap-ncat >/dev/null 2>&1' && ok "flatpak installed" || bad "flatpak"
X 'mkdir -p '$root'; cp -r /library/music '$root'/music'
snap='find / -xdev \( -path /proc -o -path /sys -o -path /tmp -o -path /pkg -o -path /library \) -prune -o -print 2>/dev/null | sort'
X "$snap > /tmp/before.txt"

say "install"
X 'flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo; flatpak install --user -y --noninteractive --bundle /pkg/'$bundle' 2>&1 | tail -4'
X "flatpak info --user $id | head -9" && ok "flatpak installed"
permissions=$(X "flatpak info --user --show-permissions $id")
echo "$permissions"
for wanted in '^shared=.*network' '^sockets=.*pulseaudio' '^org\.freedesktop\.ReserveDevice1\.\*=own$'; do
  echo "$permissions" | grep -q -- "$wanted" && ok "permission $wanted" || bad "permission $wanted is missing"
done


say "desktop entry and icon in the sandbox and exported to the host"
X "flatpak run --command=sh $id -c 'test -f /app/share/applications/$id.desktop && test -s /app/share/icons/hicolor/scalable/apps/$id.svg'" && ok "desktop file and scalable icon in /app/share" || bad "desktop file or icon missing in /app/share"
for s in 16 32 48 64 128 256; do
  X "flatpak run --command=sh $id -c 'test -s /app/share/icons/hicolor/${s}x${s}/apps/$id.png'" && ok "icon ${s}x${s}" || bad "icon ${s}x${s} missing"
done
X "grep -qx 'Terminal=true' ~/.local/share/flatpak/exports/share/applications/$id.desktop" && ok "exported desktop file has Terminal=true" || bad "desktop file not exported with Terminal=true"
X "test -e ~/.local/share/flatpak/exports/share/icons/hicolor/scalable/apps/$id.svg" && ok "icon exported to the host" || bad "icon not exported"

say "network: a server on the machine is reached from the sandbox"
X '(ncat -lk 127.0.0.1 8089 -c "printf \"HTTP/1.0 200 OK\\r\\n\\r\\nserver-says-hello\"" >/dev/null 2>&1 &) ; sleep 1'
answer=$(X "flatpak run --command=bash $id -c 'exec 3<>/dev/tcp/127.0.0.1/8089; printf \"GET / HTTP/1.0\\r\\n\\r\\n\" >&3; cat <&3'" 2>&1)
echo "$answer" | tail -2
echo "$answer" | grep -q server-says-hello && ok "the sandbox reached the server" || bad "no network in the sandbox"
refused=$(X "flatpak run --unshare=network --command=bash $id -c 'exec 3<>/dev/tcp/127.0.0.1/8089; cat <&3'" 2>&1)
echo "$refused" | grep -q server-says-hello && bad "the sandbox reached the server without the network permission" || ok "without the network permission the server is not reached"

say "version and probe (terminal through podman exec -t)"
X "flatpak run $id --version"
tmux -L fpproof -f /dev/null new-session -d -s probe -x 80 -y 24 "podman exec -it $name flatpak run $id --probe > $work/probe.out 2>&1; sleep 1"
sleep 12; tmux -L fpproof kill-server 2>/dev/null
cat $work/probe.out | tr -d '\033' | tail -3; grep -q every_key $work/probe.out && ok "--probe answered" || bad "--probe"

say "play to the file output"
cmd="podman exec -it $name flatpak run --filesystem=$root --env=DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null --env=CHILPA_DEV=1 --env=CHILPA_CAPTURE_REALTIME=1 --env=TMPDIR=$root $id --output file:capture --log $root/log \"$root/music/Anna Bell/Morning Field/1 Dew.wav\"; echo left with \$?; sleep 60"
T="tmux -L fpproof -f /dev/null"
$T new-session -d -s chilpa -x 80 -y 24 "$cmd"
waitfor() { i=0; while ! $T capture-pane -p -t chilpa | grep -q -- "$1" && [ $i -lt 400 ]; do sleep 0.2; i=$((i+1)); done
  $T capture-pane -p -t chilpa | grep -q -- "$1" && ok "screen shows: $1" || { bad "never saw: $1"; $T capture-pane -p -t chilpa; }; }
# A song given on the command line opens without a library to read; the home page of a library has a cursor that arrives late.
waitfor "Dew"
sleep 2; $T send-keys -t chilpa Enter; waitfor "0:03"
$T send-keys -t chilpa Space
$T capture-pane -p -t chilpa | head -24
sleep 0.5; $T send-keys -t chilpa C-q
waitfor "left with 0"
$T kill-server 2>/dev/null

say "compare the first samples"
n=$((2*44100*4))
X "ls -l $root/chilpa-capture.raw; wav='$root/music/Anna Bell/Morning Field/1 Dew.wav'; off=\$((\$(grep -obUa data \"\$wav\" | head -1 | cut -d: -f1) + 8)); cmp -n $n -i 0:\$off $root/chilpa-capture.raw \"\$wav\"" && ok "first $n bytes (2 s) identical to the file" || bad "samples differ"
X "grep -c 'first frame after' $root/log" >/dev/null && ok "log has first frame" || bad "log"

say "folder override and bwrap inside the sandbox"
X "flatpak run --command=sh $id -c 'command -v bwrap >/dev/null 2>&1'" && ok "bwrap is present in the Flatpak" || echo "NOTE: bwrap is not present in the Flatpak sandbox"
X "flatpak override --user --filesystem=$root:ro $id"
X "flatpak run --command=sh $id -c 'test -d $root/music'" && ok "folder override allows reading $root" || bad "folder override did not expose $root"
X "flatpak run --command=sh $id -c 'touch $root/.override-write-test 2>/dev/null'" && bad "read-only folder override allowed write" || ok "read-only folder override blocks write"
X "flatpak override --user --reset $id"

say "remove without --delete-data keeps profile folder"
X "flatpak uninstall --user -y --noninteractive $id 2>&1 | tail -3; flatpak list --user --app | grep -q Chiltuipa" && bad "still installed" || ok "removed"
X "test -d /root/.var/app/$id" && ok "profile folder kept without --delete-data" || bad "profile folder disappeared without --delete-data"

say "reinstall and remove with --delete-data clears profile folder"
X "flatpak install --user -y --noninteractive --bundle /pkg/$bundle 2>&1 | tail -2"
X "flatpak uninstall --user -y --noninteractive --delete-data $id 2>&1 | tail -3"
X "test -e /root/.var/app/$id" && bad "profile folder remained after --delete-data" || ok "profile folder removed with --delete-data"
X "$snap > /tmp/after.txt"
say "leftovers"
X "comm -13 /tmp/before.txt /tmp/after.txt | grep -Ev '^/(var/(cache|log|lib/(flatpak|dnf|rpm|systemd))|root/\.local/share/flatpak|run|etc/ld\.so\.cache|usr/lib/sysimage|mnt/proofroot)'" 
echo; [ $fail = 0 ] && echo "RESULT: PASS (flatpak)" || echo "RESULT: FAIL (flatpak)"
exit $fail
