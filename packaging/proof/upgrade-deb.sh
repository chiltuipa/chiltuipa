#!/bin/sh
# Inside a fresh Debian or Ubuntu container: an older chiltuipa deb is installed, then the new one is put on top
# with apt; the old package must be replaced by the new one (whose Depends are new: SQLite and PipeWire floors).
#   upgrade-deb.sh OLD_DEB NEW_DEB         (files in /old and /pkg)
set -u
old=$1; new=$2
fail=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq >/dev/null 2>&1
apt-get -y -qq install "/old/$old" >/dev/null 2>&1 && dpkg -s chiltuipa | grep '^Version' || bad "the old package did not install"
before=$(dpkg-query -W -f '${Version}' chiltuipa)
apt-get -y install "/pkg/$new" 2>&1 | grep -E "Unpacking|Setting up|Preparing|E:|The following"
after=$(dpkg-query -W -f '${Version}' chiltuipa)
[ "$before" != "$after" ] && ok "$before became $after" || bad "still $after"
dpkg -s chiltuipa | grep -E '^(Status|Depends)'
dpkg -s chiltuipa | grep -q '^Status: install ok installed' && ok "installed" || bad "state"
[ "$(dpkg -l chiltuipa | grep -c '^ii')" = 1 ] && ok "one chiltuipa installed" || bad "not exactly one"
[ "$(ls /usr/share/applications | grep -ci chiltuipa)" = 1 ] && ok "one desktop file" || bad "desktop files"
[ "$(find /usr/share/icons -name 'io.github.chiltuipa.Chiltuipa.*' | wc -l)" = 7 ] && ok "one set of icons" || bad "icons"
chiltuipa --version | grep -q '^chiltuipa [0-9]' && ok "starts: $(chiltuipa --version | head -1)" || bad "does not start"
dpkg -V chiltuipa && ok "files verify" || bad "dpkg -V"
apt-get -y purge chiltuipa >/dev/null 2>&1; dpkg -s chiltuipa >/dev/null 2>&1 && bad "still installed" || ok "removed"
[ -z "$(find /usr -iname '*chiltuipa*' 2>/dev/null)" ] && ok "nothing left under /usr" || { bad "left:"; find /usr -iname '*chiltuipa*'; }
[ $fail = 0 ] && echo "RESULT: PASS (upgrade from $old)" || echo "RESULT: FAIL (upgrade from $old)"
exit $fail
