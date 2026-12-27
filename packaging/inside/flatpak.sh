#!/bin/sh
# In the flatpak container: flatpak-builder, then one bundle file.
set -eu
. /packaging/version.sh
export HOME=/work/home
mkdir -p "$HOME"
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
cp /packaging/flatpak/io.github.chiltuipa.Chiltuipa.yml /work/
cd /work
flatpak-builder --user --install-deps-from=flathub --force-clean --disable-rofiles-fuse \
  --jobs="$JOBS" --state-dir=/work/state --repo=/work/repo /work/builddir io.github.chiltuipa.Chiltuipa.yml
flatpak build-bundle /work/repo "/out/$FLATPAK_FILE" io.github.chiltuipa.Chiltuipa \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
ls -l /out/*.flatpak
