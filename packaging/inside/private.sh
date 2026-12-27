#!/bin/sh
# In the AlmaLinux 9 container (old.Containerfile), after old.sh: what the packages for old systems carry
# (RHEL, AlmaLinux, Rocky 9; Ubuntu 22.04, Linux Mint 21), and what every package built from this program needs:
#   /out/private/sqlite/libsqlite3.so.0   a recent SQLite, used by the program only (never put in a system folder)
#   /out/private/pipewire/                the PipeWire client library with its plugins (for Ubuntu 22.04 and Mint 21)
#   /out/private/share/                   manual page and completions, made by the program itself
#   /out/private/licenses/                the licences of the libraries above
set -eu
. /packaging/version.sh
. /packaging/appimage/tools.lock
w=/tmp/pv; rm -rf $w /out/private; mkdir -p $w /out/private/licenses /out/private/share
SQLITE_DEST=/out/private/sqlite; . /packaging/inside/sqlite.sh
pw=/out/private/pipewire; mkdir -p $pw/spa-0.2 $pw/config
cp -L /usr/lib64/libpipewire-0.3.so.0 $pw/
cp -a /usr/lib64/pipewire-0.3 $pw/pipewire-0.3
for d in support audioconvert audiomixer control; do cp -a /usr/lib64/spa-0.2/$d $pw/spa-0.2/$d; done
cp -a /usr/share/pipewire/. $pw/config/
# SQLite is public domain; PipeWire is under the MIT licence.
for p in sqlite-libs pipewire-libs; do [ -d /usr/share/licenses/$p ] && cp -r /usr/share/licenses/$p /out/private/licenses/$p; done
echo "SQLite: public domain (built from the pinned source archive $SQLITE_URL)" > /out/private/licenses/README
# The program prints its manual page and completions itself (through files, so a failure stops the build).
s=/out/private/share
/out/old/chiltuipa --man > $s/chiltuipa.1
for sh in bash zsh fish; do /out/old/chiltuipa --completion $sh > $s/chiltuipa.$sh; done
ls -lR /out/private | head -30
