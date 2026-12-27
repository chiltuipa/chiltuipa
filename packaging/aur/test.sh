#!/bin/bash
# Builds chiltuipa-bin from the archive of packaging/build.sh in an Arch Linux container, as makepkg does for a
# user of the AUR, and checks it with namcap. The result is build/out/chiltuipa-bin-*.pkg.tar.zst.
#   packaging/aur/test.sh
# Needs podman and the archive in build/out. The version of the build (version.sh) replaces pkgver, and the
# local archive replaces the download (makepkg uses a file of the right name that is already there).
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
work=${WORK:-$repo/build}
cd "$repo"; . packaging/version.sh
case $PKG_VERSION in *~*) echo "a release candidate has no pacman package (the AUR is for final releases); nothing made"; exit 0;; esac
cp "$work/out/$TAR_FILE" /dev/null
podman run --rm --security-opt label=disable -v "$work/out:/out" -v "$repo/packaging/aur:/aur:ro" -e PKG_VERSION -e TAR_FILE docker.io/library/archlinux:latest sh -c '
set -eu
pacman -Syu --noconfirm --needed base-devel namcap pacman-contrib alsa-lib dbus libpipewire libpulse openssl-3 sqlite hicolor-icon-theme >/dev/null
useradd -m b; mkdir /home/b/w; cp /aur/PKGBUILD /home/b/w/; cp "/out/$TAR_FILE" /home/b/w/; chown -R b /home/b/w
cd /home/b/w
sed -i "s/^pkgver=.*/pkgver=$PKG_VERSION/" PKGBUILD
su b -c "updpkgsums && makepkg --printsrcinfo > .SRCINFO && makepkg -f --nodeps" 2>&1 | tail -12
echo "== namcap PKGBUILD"; namcap PKGBUILD || true
echo "== namcap package"; namcap chiltuipa-bin-*.pkg.tar.zst || true
echo "== files"; tar -tf chiltuipa-bin-*.pkg.tar.zst | grep -v "/$" | head -30
cp chiltuipa-bin-*.pkg.tar.zst /out/
'
