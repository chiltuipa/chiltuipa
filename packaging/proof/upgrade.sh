#!/bin/sh
# Inside a fresh Fedora container: an older chiltuipa rpm is installed, then the new one is put on
# top with dnf upgrade; the old package must be replaced by the new one, with nothing left of it.
#   upgrade.sh OLD_RPM NEW_RPM         (files in /pkg and /old, names as arguments)
set -u
old=$1; new=$2
fail=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
dnf -y -q install "/old/$old" >/dev/null 2>&1 && rpm -q chiltuipa || bad "the old package did not install"
before=$(rpm -q chiltuipa)
dnf -y upgrade "/pkg/$new" 2>&1 | grep -E "Upgrading|Installing|Removing|Complete|Error|Problem"
after=$(rpm -q chiltuipa)
[ "$before" != "$after" ] && ok "$before became $after" || bad "still $after"
[ "$(rpm -q chiltuipa | wc -l)" = 1 ] && ok "one chiltuipa installed" || bad "two chiltuipa installed"
new_id=io.github.chiltuipa.Chiltuipa; old_id=io.github.aclater.Chiltuipa
# one desktop file and one set of icons, none of the old ID left (the upgrade from before the ID change)
[ "$(ls /usr/share/applications | grep -ci chiltuipa)" = 1 ] && [ -f /usr/share/applications/$new_id.desktop ] && ok "one desktop file, $new_id.desktop" || { bad "desktop files:"; ls /usr/share/applications | grep -i chiltuipa; }
[ -z "$(find /usr/share -name "$old_id*" 2>/dev/null)" ] && ok "nothing of $old_id left" || { bad "left of $old_id:"; find /usr/share -name "$old_id*"; }
[ "$(find /usr/share/icons -name "$new_id.*" | wc -l)" = 7 ] && ok "one set of icons (6 png, 1 svg)" || { bad "icons:"; find /usr/share/icons -iname "*chiltuipa*"; }
[ -z "$(find /usr/share/icons /usr/share/applications -iname "*chiltuipa*" ! -name "$new_id.*")" ] && ok "no other file with the name" || bad "other files"
chiltuipa --version
rpm -V chiltuipa && ok "files verify" || bad "rpm -V"
[ $fail = 0 ] && echo "RESULT: PASS (upgrade from $old)" || echo "RESULT: FAIL (upgrade from $old)"
exit $fail
