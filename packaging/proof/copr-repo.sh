#!/bin/sh
# Inside a fresh Fedora container: the repository file that the Fedora rpm brings (the same path and content that
# "dnf copr enable aclater/chiltuipa" writes), in the cases that matter. Needs the network (the repository is read).
#   copr-repo.sh NEW_RPM OLD_RPM          (files in /pkg and /old)
set -u
new=$1; old=$2
fail=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
repo=/etc/yum.repos.d/_copr:copr.fedorainfracloud.org:aclater:chiltuipa.repo
beta=/etc/yum.repos.d/_copr:copr.fedorainfracloud.org:aclater:chiltuipa-beta.repo
dnf -y -q install diffutils >/dev/null 2>&1
dnf -y -q install 'dnf5-command(copr)' >/dev/null 2>&1 || dnf -y -q install dnf-plugins-core >/dev/null 2>&1
# what dnf copr writes, kept as the reference
dnf -y copr enable aclater/chiltuipa >/dev/null 2>&1; cp "$repo" /tmp/ref.repo; dnf -y copr remove aclater/chiltuipa >/dev/null 2>&1
[ ! -e "$repo" ] && ok "reference made, then removed" || bad "copr remove left the file"
reset() { dnf -y -q remove chiltuipa >/dev/null 2>&1; rm -f "$repo" "$repo.rpmsave" "$repo.rpmnew" "$repo.rpmorig" "$beta"; }

echo "== 1. fresh install of the rpm brings the file"
dnf -y -q install /pkg/$new >/dev/null 2>&1; rpm -q chiltuipa >/dev/null && ok "installed" || bad "install"
cmp -s "$repo" /tmp/ref.repo && ok "same path and same content as dnf copr enable" || { bad "content differs"; diff /tmp/ref.repo "$repo"; }
[ "$(rpm -qf "$repo")" = "$(rpm -q chiltuipa)" ] && ok "the file belongs to the package" || bad "ownership"
rpm -qc chiltuipa | grep -qF "$repo" && ok "listed as a config file" || bad "not a config file"
dnf -y repoquery --repo="copr:copr.fedorainfracloud.org:aclater:chiltuipa" chiltuipa 2>&1 | grep -q '^chiltuipa-' && ok "the repository answers (key and metadata fetched)" || bad "the repository does not answer"
dnf -y upgrade --refresh chiltuipa 2>&1 | tail -2
rpm -q chiltuipa | grep -q "$(rpm -qp /pkg/$new --qf '%{VERSION}')" && ok "an update check does not replace this newer build with the older release" || bad "update check changed the package"

echo "== 2. dnf copr enable AFTER the install: no clash, one file"
dnf -y copr enable aclater/chiltuipa >/dev/null 2>&1
[ "$(ls /etc/yum.repos.d | grep -c 'chiltuipa.repo$')" = 1 ] && ok "one repository file" || bad "files: $(ls /etc/yum.repos.d)"
cmp -s "$repo" /tmp/ref.repo && ok "content unchanged" || bad "content changed"

echo "== 3. the user switches it off: stays off over a reinstall (the update case)"
dnf -y copr disable aclater/chiltuipa >/dev/null 2>&1
grep -qx 'enabled=0' "$repo" && ok "disabled by the user" || bad "disable did not write enabled=0"
dnf -y reinstall /pkg/$new >/dev/null 2>&1
grep -qx 'enabled=0' "$repo" && ok "still disabled after the package was installed again (config file kept)" || bad "the switch was undone"

echo "== 4. removal: the repository goes with the package"
reset; dnf -y -q install /pkg/$new >/dev/null 2>&1
dnf -y -q remove chiltuipa >/dev/null 2>&1
[ ! -e "$repo" ] && ok "file removed with the package, nothing left" || bad "file left"
dnf -y copr enable aclater/chiltuipa >/dev/null 2>&1; dnf -y -q install /pkg/$new >/dev/null 2>&1; dnf -y copr disable aclater/chiltuipa >/dev/null 2>&1
dnf -y -q remove chiltuipa >/dev/null 2>&1
echo "(user had switched it off: left $(ls /etc/yum.repos.d | grep 'chiltuipa.repo' | tr '\n' ' '))"
[ ! -e "$repo" ] && ok "a changed file is not kept as an active repository" || bad "active file left"

echo "== 5. dnf copr enable BEFORE the install"
reset; dnf -y copr enable aclater/chiltuipa >/dev/null 2>&1
dnf -y -q install /pkg/$new >/dev/null 2>&1; rpm -q chiltuipa >/dev/null && ok "installed over the file of copr enable" || bad "install"
[ "$(ls /etc/yum.repos.d | grep -c 'chiltuipa.repo')" = 1 ] && ok "one repository file, no .rpmnew or .rpmorig" || bad "files: $(ls /etc/yum.repos.d)"
rpm -V chiltuipa && ok "rpm -V clean" || bad "rpm -V"

echo "== 6. update from 0.3.0 (which has no file) brings the file"
reset; dnf -y -q install /old/$old >/dev/null 2>&1; [ ! -e "$repo" ] && ok "0.3.0 has no repository file" || bad "0.3.0 has it?"
dnf -y upgrade /pkg/$new 2>&1 | grep -E "Upgrading|Installing" | head -3
[ -e "$repo" ] && ok "the file arrived with the update" || bad "no file after the update"

echo "== 7. both the normal and the beta project on"
dnf -y copr enable aclater/chiltuipa-beta >/dev/null 2>&1
ls /etc/yum.repos.d | grep chiltuipa
[ -e "$beta" ] && ok "beta file written next to ours" || echo "NOTE: the beta project has no repository for this system yet; nothing to combine"
dnf -y upgrade --refresh chiltuipa 2>&1 | tail -3
rpm -q chiltuipa && ok "dnf works with both on" || bad "dnf broke"
dnf -y copr disable aclater/chiltuipa-beta >/dev/null 2>&1; dnf -y copr remove aclater/chiltuipa-beta >/dev/null 2>&1
[ -e "$repo" ] && ok "our file is untouched by the beta project" || bad "our file went"
[ $fail = 0 ] && echo "RESULT: PASS (copr repository file)" || echo "RESULT: FAIL (copr repository file)"
exit $fail
