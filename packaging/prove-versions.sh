#!/bin/bash
# Proof of the order of the versions and of an upgrade from each older package, with dnf and dpkg:
#   packaging/prove-versions.sh OLD_RPM...
# OLD_RPM are older chiltuipa rpms in build/old (for example the first package 0.1.0-2 and a
# 0.1.0^DATE.N.gSHA build from COPR). The new rpm is the one build.sh made in build/out.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
work=${WORK:-$repo/build}
cd "$repo"
. packaging/version.sh
podman run --rm --security-opt label=disable -v "$repo/packaging/proof:/proof:ro" registry.fedoraproject.org/fedora:45 sh /proof/versions.sh rpm "$PKG_VERSION"
for image in docker.io/library/debian:13 docker.io/library/ubuntu:24.04; do
    podman run --rm --security-opt label=disable -v "$repo/packaging/proof:/proof:ro" "$image" sh /proof/versions.sh deb "$PKG_VERSION"
done
for old in "$@"; do
    podman run --rm --security-opt label=disable -v "$repo/packaging/proof:/proof:ro" -v "$work/out:/pkg:ro" -v "$work/old:/old:ro" \
        registry.fedoraproject.org/fedora:45 sh /proof/upgrade.sh "$old" "$RPM_FILE"
done
