#!/bin/bash
# Proof in a fresh container of the target system:
#   packaging/prove.sh rpm registry.fedoraproject.org/fedora:45
#   packaging/prove.sh deb docker.io/library/debian:13
# Needs the packages and the library from packaging/build.sh in build/out.
# RPM_FILE, DEB_FILE, TAR_FILE and FLATPAK_FILE name the packages (default: version.sh);
# "chiltuipa --version" has to show the version and the commit of version.sh (EXPECT_COMMIT sets another commit).
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
work=${WORK:-$repo/build}
kind=$1; image=$2
cd "$repo"
. packaging/version.sh
# The sandbox test (bwrap, as the plugins use it) needs these three; they relax the test container, not the program.
extra=(--security-opt unmask=ALL --security-opt seccomp=unconfined --cap-add=SYS_ADMIN); if [ -n "${AI_FUSE:-}" ]; then extra+=(--device /dev/fuse); fi
if [ "$kind" = flatpak ]; then extra=(--security-opt seccomp=unconfined --security-opt unmask=ALL --cap-add=SYS_ADMIN --cap-add=NET_ADMIN --device /dev/fuse); fi
podman run --rm -t --memory="${MEMORY:-8g}" --cpus="${CPUS:-8}" --security-opt label=disable "${extra[@]}" \
    -e PKG_VERSION -e PKG_COMMIT -e RELEASE -e RPM_FILE -e DEB_FILE -e TAR_FILE -e FLATPAK_FILE -e APPIMAGE_FILE -e AI_FUSE -e EXPECT_COMMIT \
    -v "$repo/packaging:/packaging:ro" \
    -v "$work/out:/pkg:ro" -v "$work/out/library:/library:ro" -v "$repo/packaging/proof:/proof:ro" \
    "$image" sh /proof/prove.sh "$kind"
