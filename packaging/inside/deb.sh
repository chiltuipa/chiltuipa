#!/bin/sh
# In the Ubuntu 24.04 container: the deb and the plain archive, from the program built by old.sh (glibc 2.34).
set -eu
. /packaging/version.sh
root=/tmp/deb; rm -rf $root /tmp/shl; mkdir -p $root/usr/bin $root/usr/share/doc/chiltuipa $root/DEBIAN /tmp/shl/debian
install -m755 /out/old/chiltuipa $root/usr/bin/chiltuipa
# The program prints its manual page and completions itself. Through files and not a pipe, so a program that fails stops the build.
$root/usr/bin/chiltuipa --man > /tmp/shl/chiltuipa.1
for sh in bash zsh fish; do $root/usr/bin/chiltuipa --completion $sh > /tmp/shl/chiltuipa.$sh; done
gzip -9n /tmp/shl/chiltuipa.1
install -Dm644 /tmp/shl/chiltuipa.1.gz $root/usr/share/man/man1/chiltuipa.1.gz
install -Dm644 /tmp/shl/chiltuipa.bash $root/usr/share/bash-completion/completions/chiltuipa
install -Dm644 /tmp/shl/chiltuipa.zsh $root/usr/share/zsh/vendor-completions/_chiltuipa
install -Dm644 /tmp/shl/chiltuipa.fish $root/usr/share/fish/vendor_completions.d/chiltuipa.fish
for s in 16 32 48 64 128 256; do install -Dm644 /packaging/desktop/icons/$s.png $root/usr/share/icons/hicolor/${s}x${s}/apps/io.github.chiltuipa.Chiltuipa.png; done
install -Dm644 /packaging/desktop/io.github.chiltuipa.Chiltuipa.svg $root/usr/share/icons/hicolor/scalable/apps/io.github.chiltuipa.Chiltuipa.svg
install -Dm644 /packaging/desktop/io.github.chiltuipa.Chiltuipa.desktop $root/usr/share/applications/io.github.chiltuipa.Chiltuipa.desktop
d=$root/usr/share/doc/chiltuipa
cp /repo/README.md /out/licenses/THIRD-PARTY-LICENSES.txt $d/
cp /out/licenses/LICENSE $d/LICENSE
cp /out/licenses/LICENSE.chilpa $d/LICENSE.chilpa
cat > $d/copyright <<'EOT'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: chiltuipa
Source: https://github.com/chiltuipa/chiltuipa

Files: *
Copyright: 2026 Adam Clater
           2026 vicrodh (Chilpa, which this program is built on)
License: Apache-2.0 and Apache-2.0 WITH LLVM-exception and BSD-2-Clause and BSD-3-Clause and CC0-1.0 and CDLA-Permissive-2.0 and ISC and MIT and MPL-2.0 and Unicode-3.0 and Unlicense and Zlib
 The text of this program's own code is in /usr/share/doc/chiltuipa/LICENSE (MIT) and
 Chilpa's own text is in /usr/share/doc/chiltuipa/LICENSE.chilpa (MIT).
 The full licence texts and source locations of the Rust crates linked into the program
 are in /usr/share/doc/chiltuipa/THIRD-PARTY-LICENSES.txt.
EOT
cd /tmp/shl
# Written by hand, not by dpkg-shlibdeps: the program is built on another system, and the names differ between
# releases (the t64 libraries of Debian 13 and Ubuntu 24.04, the plain names before). Each is an alternative.
deps="libc6 (>= 2.34), libasound2t64 | libasound2, libdbus-1-3, libpipewire-0.3-0t64 | libpipewire-0.3-0 (>= 0.3.50), libpulse0, libsqlite3-0 (>= 3.38), libssl3t64 | libssl3, libgcc-s1"
echo "Depends: $deps"
size=$(du -sk --exclude=DEBIAN $root | cut -f1)
cat > $root/DEBIAN/control <<EOT
Package: chiltuipa
Version: $DEB_VERSION
Architecture: $DEB_ARCH
Maintainer: aclater <105859+aclater@users.noreply.github.com>
Section: sound
Priority: optional
Installed-Size: $size
Depends: $deps
Recommends: chiltuipa-dj-models
Replaces: chilpa-tui
Conflicts: chilpa-tui
Provides: chilpa-tui
Homepage: https://github.com/chiltuipa/chiltuipa
Description: music player for your terminal
 A music player for your terminal: library, search, queue and playback.
 It has its own program name, chiltuipa.
EOT
find $root -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group -Zxz --build $root "/out/$DEB_FILE"
dpkg-deb -I "/out/$DEB_FILE"
lintian "/out/$DEB_FILE" || true

# The deb for Ubuntu 22.04 and Linux Mint 21 (whose SQLite is 3.37 and PipeWire 0.3.48): the same program, with a SQLite
# and a PipeWire client library of its own in /usr/lib/chiltuipa, found through the script at /usr/bin/chiltuipa only.
# Nothing of the system is replaced. The PipeWire library is used only when the system's is older than 0.3.50.
l=/tmp/debold; rm -rf $l; cp -a $root $l
mkdir -p $l/usr/lib/chiltuipa
mv $l/usr/bin/chiltuipa $l/usr/lib/chiltuipa/chiltuipa
install -m755 /packaging/legacy/chiltuipa.sh $l/usr/bin/chiltuipa
cp -a /out/private/sqlite $l/usr/lib/chiltuipa/sqlite
cp -a /out/private/pipewire $l/usr/lib/chiltuipa/pipewire
cp -a /out/private/licenses $l/usr/share/doc/chiltuipa/private-libraries
cat >> $l/usr/share/doc/chiltuipa/copyright <<'EOT'

Files: usr/lib/chiltuipa/sqlite/*
Copyright: SQLite authors
License: blessing
 Private SQLite library of this package, used by chiltuipa only. It gets security fixes only with new releases of
 chiltuipa, not with the updates of the system. The licence text is in /usr/share/doc/chiltuipa/private-libraries.

Files: usr/lib/chiltuipa/pipewire/*
Copyright: 2018-2025 the PipeWire authors
License: MIT
 Private PipeWire client library of this package, used by chiltuipa only. It gets security fixes only with new releases of
 chiltuipa, not with the updates of the system. The licence text is in /usr/share/doc/chiltuipa/private-libraries.
EOT
old_deps="libc6 (>= 2.34), libasound2, libdbus-1-3, libpipewire-0.3-0, libpulse0, libssl3, libgcc-s1"
echo "Depends (Ubuntu 22.04): $old_deps"
sed -i "s|^Depends: .*|Depends: $old_deps|; s|^Installed-Size: .*|Installed-Size: $(du -sk --exclude=DEBIAN $l | cut -f1)|" $l/DEBIAN/control
find $l -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group -Zxz --build $l "/out/$DEB_UBUNTU2204_FILE"
dpkg-deb -I "/out/$DEB_UBUNTU2204_FILE" | head -20

# The plain archive, built on the same old glibc.
t=${TAR_FILE%.tar.gz}
rm -rf /tmp/$t; mkdir -p /tmp/$t/licenses
install -m755 $root/usr/bin/chiltuipa /tmp/$t/chiltuipa
cp /repo/README.md /tmp/$t/
# The files a package puts under /usr/share (manual page, completions, menu entry, icons, appstream data): the AUR package copies them.
mkdir -p /tmp/$t/share
cp -a $root/usr/share/man $root/usr/share/bash-completion $root/usr/share/zsh $root/usr/share/fish $root/usr/share/icons $root/usr/share/applications /tmp/$t/share/
mkdir -p /tmp/$t/share/metainfo; cp /packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml /tmp/$t/share/metainfo/
sed -i "s|<release version=\"[^\"]*\"|<release version=\"$PKG_VERSION\"|" /tmp/$t/share/metainfo/io.github.chiltuipa.Chiltuipa.metainfo.xml
cp /out/licenses/LICENSE /out/licenses/LICENSE.chilpa /out/licenses/THIRD-PARTY-LICENSES.txt /tmp/$t/licenses/
# Separate deb package for the DJ models (main package Recommends it), and bundled in the plain archive (used by Arch).
if [ -d /out/dj-models/models ] && [ -n "$(ls -A /out/dj-models/models 2>/dev/null)" ]; then
    m=/tmp/debdj; rm -rf $m
    mkdir -p $m/usr/share/chiltuipa/models $m/usr/share/doc/chiltuipa-dj-models $m/DEBIAN
    cp -a /out/dj-models/models/. $m/usr/share/chiltuipa/models/
    chmod 0644 $m/usr/share/chiltuipa/models/*
    if [ -d /out/dj-models/licenses ]; then
        cp -a /out/dj-models/licenses/. $m/usr/share/doc/chiltuipa-dj-models/
        chmod 0644 $m/usr/share/doc/chiltuipa-dj-models/*
    fi
    cat > $m/usr/share/doc/chiltuipa-dj-models/copyright <<'EOT'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: chiltuipa-dj-models
Source: https://github.com/chiltuipa/chiltuipa

Files: *
Copyright: Beat This! (CPJKU), PretrainedSED (Florian Schmid), SC-Former Small (Roman Solovyev / ZFTurbo), Spleeter (Deezer)
License: MIT
 Individual model licence texts and training-data notes are in
 /usr/share/doc/chiltuipa-dj-models/.
EOT
    msize=$(du -sk --exclude=DEBIAN $m | cut -f1)
    cat > $m/DEBIAN/control <<EOT
Package: chiltuipa-dj-models
Version: $DEB_VERSION
Architecture: all
Maintainer: aclater <105859+aclater@users.noreply.github.com>
Section: sound
Priority: optional
Installed-Size: $msize
Homepage: https://github.com/chiltuipa/chiltuipa
Description: pre-trained models for chiltuipa DJ mode
 Beat, voice and stem-separation models for chiltuipa DJ mode so :dj works
 right after installation without downloading anything.
EOT
    find $m -type d -exec chmod 755 {} +
    dj_deb="/out/chiltuipa-dj-models_${DEB_VERSION}_all.deb"
    dpkg-deb --root-owner-group -Zxz --build $m "$dj_deb"
    dpkg-deb -I "$dj_deb" | head -20
    mkdir -p /tmp/$t/share/chiltuipa/models /tmp/$t/licenses/models
    cp -a /out/dj-models/models/. /tmp/$t/share/chiltuipa/models/
    chmod 0644 /tmp/$t/share/chiltuipa/models/*
    if [ -d /out/dj-models/licenses ]; then
        cp -a /out/dj-models/licenses/. /tmp/$t/licenses/models/
        chmod 0644 /tmp/$t/licenses/models/*
    fi
elif [ "${CHILTUIPA_RELEASE:-0}" = 1 ]; then
    echo "deb.sh: CHILTUIPA_RELEASE=1 requires staged DJ models in /out/dj-models/models" >&2
    exit 1
else
    echo "NOTICE: chiltuipa-dj-models deb and archive models skipped (no DJ models staged in /out/dj-models/models)." >&2
fi
tar -C /tmp --owner=0 --group=0 -czf "/out/$TAR_FILE" $t
objdump -T /tmp/$t/chiltuipa | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1 | sed 's/^/oldest glibc that runs it: /'
readelf -d /tmp/$t/chiltuipa | grep NEEDED
