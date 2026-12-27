#!/bin/bash
# What COPR does, in a container of the target system: make the source rpm with .copr/Makefile's script, install the
# build dependencies by that system's own names, build the rpm from source (network on, like COPR). The rpm comes
# out in $OUT; prove it with prove.sh afterwards (RPM_FILE=name packaging/prove.sh rpm IMAGE).
#   packaging/proof/copr-build.sh registry.opensuse.org/opensuse/tumbleweed OUT-FOLDER
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
image=$1; out=$2; mkdir -p "$out"
podman run --rm --memory="${MEMORY:-12g}" --cpus="${CPUS:-6}" --security-opt label=disable -v "$repo:/repo:ro" -v "$out:/out" "$image" sh -ec '
. /etc/os-release
if command -v zypper >/dev/null 2>&1; then
  zypper -q --non-interactive install rpm-build tar gzip git-core make which awk >/dev/null
else
  dnf -y -q install dnf-plugins-core rpm-build tar gzip git-core make >/dev/null
  case "$ID" in rhel|almalinux|rocky|centos) dnf config-manager --set-enabled crb 2>/dev/null || dnf config-manager --set-enabled powertools 2>/dev/null || true ;; esac
fi
git config --global --add safe.directory /repo
rm -rf /tmp/w && git clone -q /repo /tmp/w && cd /tmp/w && git checkout -q "$(git -C /repo rev-parse HEAD)"
sh .copr/srpm.sh /tmp/srpm /tmp/w/packaging/rpm/chiltuipa.spec
if command -v zypper >/dev/null 2>&1; then
  zypper -q --non-interactive install $(rpm -qpR /tmp/srpm/*.src.rpm | grep -v "^rpmlib" | sed "s/ .*//") >/dev/null
else
  dnf -y -q builddep /tmp/srpm/*.src.rpm
fi
echo "system: $PRETTY_NAME"; rustc --version
rpmbuild --rebuild --define "_topdir /tmp/rb" /tmp/srpm/*.src.rpm 2>&1 | tail -25
cp /tmp/rb/RPMS/x86_64/chiltuipa-*.rpm /tmp/srpm/*.src.rpm /out/
ls -l /out; rpm -qp --requires /out/chiltuipa-*.x86_64.rpm | sort -u
'
