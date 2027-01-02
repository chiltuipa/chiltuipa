#!/bin/sh
# In the AlmaLinux 9 container (old.Containerfile): the AppImage, from the program old.sh built (glibc 2.34).
# Needs the network for the two tools (pinned and checked by sha256 in appimage/tools.lock).
set -eu
. /packaging/version.sh
. /packaging/appimage/tools.lock
w=/tmp/ai; rm -rf $w; mkdir -p $w/tools $w/AppDir
get() { curl -fsSL -o "$2" "$1"; echo "$3  $2" | sha256sum -c -; }
get "$APPIMAGETOOL_URL" $w/tools/appimagetool "$APPIMAGETOOL_SHA256"
get "$RUNTIME_URL" $w/tools/runtime "$RUNTIME_SHA256"
chmod +x $w/tools/appimagetool
A=$w/AppDir; id=io.github.chiltuipa.Chiltuipa
mkdir -p $A/usr/bin $A/usr/lib/fallback $A/usr/share/doc/chiltuipa $A/usr/share/metainfo $A/usr/share/applications
install -m755 /out/old/chiltuipa $A/usr/bin/chiltuipa
install -m755 /packaging/appimage/AppRun $A/AppRun
# Fallback library (used only when the host lacks it): OpenSSL 3. SQLite is built here and always used.
for so in libssl.so.3 libcrypto.so.3; do cp -L "$(ldconfig -p | sed -n "s|.*$so .*=> ||p" | head -1)" $A/usr/lib/fallback/$so; done
cp /packaging/desktop/$id.desktop $A/$id.desktop; cp /packaging/desktop/$id.desktop $A/usr/share/applications/
sed -i 's|^Exec=.*|Exec=chiltuipa|' $A/$id.desktop
cp /packaging/desktop/icons/256.png $A/$id.png; cp $A/$id.png $A/.DirIcon
cp /packaging/flatpak/$id.metainfo.xml $A/usr/share/metainfo/
sed -i "s|<release version=\"[^\"]*\"|<release version=\"$PKG_VERSION\"|" $A/usr/share/metainfo/$id.metainfo.xml
cp /repo/README.md /out/licenses/THIRD-PARTY-LICENSES.txt /out/licenses/LICENSE /out/licenses/LICENSE.chilpa $A/usr/share/doc/chiltuipa/
if [ -d /out/dj-models/models ] && [ -n "$(ls -A /out/dj-models/models 2>/dev/null)" ]; then
    mkdir -p $A/usr/share/chiltuipa/models $A/usr/share/doc/chiltuipa/models-licenses
    cp -a /out/dj-models/models/. $A/usr/share/chiltuipa/models/
    chmod 0644 $A/usr/share/chiltuipa/models/*
    if [ -d /out/dj-models/licenses ]; then
        cp -a /out/dj-models/licenses/. $A/usr/share/doc/chiltuipa/models-licenses/
        chmod 0644 $A/usr/share/doc/chiltuipa/models-licenses/*
    fi
elif [ "${CHILTUIPA_RELEASE:-0}" = 1 ]; then
    echo "appimage.sh: CHILTUIPA_RELEASE=1 requires staged DJ models in /out/dj-models/models" >&2
    exit 1
else
    echo "NOTICE: AppImage built without DJ models (no DJ models staged in /out/dj-models/models)." >&2
fi
SQLITE_DEST=$A/usr/lib/sqlite; . /packaging/inside/sqlite.sh
pw=$A/usr/lib/pipewire-fallback; mkdir -p $pw/spa-0.2 $pw/config
cp -L /usr/lib64/libpipewire-0.3.so.0 $pw/
cp -a /usr/lib64/pipewire-0.3 $pw/pipewire-0.3
for d in support audioconvert audiomixer control; do cp -a /usr/lib64/spa-0.2/$d $pw/spa-0.2/$d; done
cp -a /usr/share/pipewire/. $pw/config/
# libssl and libcrypto of AlmaLinux are under the Apache licence 2.0 (OpenSSL 3), SQLite is public domain.
for p in openssl-libs sqlite-libs pipewire-libs; do [ -d /usr/share/licenses/$p ] && cp -r /usr/share/licenses/$p $A/usr/share/doc/chiltuipa/license-$p; done
out=/out/$APPIMAGE_FILE; rm -f "$out" "$out.zsync"
cd /out
update_info=${APPIMAGE_UPDATE_INFO:-"gh-releases-zsync|chiltuipa|chiltuipa|latest|chiltuipa-*-x86_64.AppImage.zsync"}
ARCH=x86_64 $w/tools/appimagetool --appimage-extract-and-run --runtime-file $w/tools/runtime --no-appstream \
    -u "$update_info" $A "$out"
ls -l "$out" "$out.zsync"
