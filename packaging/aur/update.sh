#!/bin/bash
# Writes version and checksum of the newest GitHub release into PKGBUILD and makes .SRCINFO again.
#   packaging/aur/update.sh [TAG]       (default: the latest release; needs gh, and podman for .SRCINFO)
# Run it after a release is published; then do the three steps of packaging/aur/README.md.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=${REPO:-chiltuipa/chiltuipa}
tag=${1:-$(gh api "repos/$repo/releases/latest" --jq .tag_name)}
ver=${tag#v}
case $ver in *-rc*|*~*) echo "a release candidate is not for the AUR" >&2; exit 1;; esac
[[ $ver =~ ^[0-9]+(\.[0-9]+)*$ ]] || { echo "the version '$ver' is not digits and dots; nothing was written" >&2; exit 1; }
sum=$(gh api "repos/$repo/releases/tags/$tag" --jq ".assets[] | select(.name == \"chiltuipa-$ver-x86_64-linux.tar.gz\") | .digest" | sed 's/^sha256://')
[[ $sum =~ ^[0-9a-f]{64}$ ]] || { echo "the release $tag has no archive with a checksum" >&2; exit 1; }
sed -i -e "s/^pkgver=.*/pkgver=$ver/" -e "s/^pkgrel=.*/pkgrel=1/" -e "s/^sha256sums=.*/sha256sums=('$sum')/" "$here/PKGBUILD"
podman run --rm -v "$here:/pkg:Z" docker.io/library/archlinux:latest sh -c 'useradd -m b && cp /pkg/PKGBUILD /home/b/ && chown b /home/b/PKGBUILD && cd /home/b && su b -c "makepkg --printsrcinfo" > /pkg/.SRCINFO'
echo "PKGBUILD and .SRCINFO are for $ver"
