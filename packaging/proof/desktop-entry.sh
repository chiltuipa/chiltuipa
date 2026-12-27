#!/bin/sh
# Inside a fresh Fedora container with /pkg (the packages): installs the rpm, starts chiltuipa on a
# private session bus and checks that the DesktopEntry of its media controls (MPRIS) is the name of
# the installed desktop file, and that the file and the icon are there.
#   desktop-entry.sh RPM_FILE
set -u
rpmfile=$1
fail=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
dnf -y -q install "/pkg/$rpmfile" tmux dbus-daemon dbus-tools >/dev/null 2>&1 && ok "installed $(rpm -q chiltuipa)" || bad "install"
DBUS_SESSION_BUS_ADDRESS=$(dbus-daemon --session --fork --print-address)
export DBUS_SESSION_BUS_ADDRESS
export HOME=/tmp/home; mkdir -p $HOME
tmux -L de new-session -d -x 120 -y 30 "chiltuipa 2>/tmp/err.txt; sleep 600"
entry=
for i in $(seq 1 30); do
  entry=$(dbus-send --session --print-reply --dest=org.mpris.MediaPlayer2.chiltuipa /org/mpris/MediaPlayer2 \
    org.freedesktop.DBus.Properties.Get string:org.mpris.MediaPlayer2 string:DesktopEntry 2>/dev/null | sed -n 's/.*string "\(.*\)"/\1/p')
  [ -n "$entry" ] && break; sleep 1
done
echo "DesktopEntry on the bus: $entry"
[ -n "$entry" ] && [ -f "/usr/share/applications/$entry.desktop" ] && ok "DesktopEntry $entry matches /usr/share/applications/$entry.desktop" || bad "no installed desktop file for DesktopEntry '$entry'"
ls /usr/share/icons/hicolor/scalable/apps/$entry.svg >/dev/null 2>&1 && ok "icon $entry installed" || bad "icon missing"
tmux -L de kill-server 2>/dev/null
[ $fail = 0 ] && echo "RESULT: PASS" || { echo "RESULT: FAIL"; cat /tmp/err.txt; }
exit $fail
