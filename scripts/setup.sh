#!/bin/sh
# Puts the crate into a clone of Chilpa at the commit it was written for.
# SETUP_SKIP_LOCK=1 leaves out patches/0002-lock.patch (the generator of it uses that).
set -e
here=$(cd "$(dirname "$0")" && pwd)
cd "${1:?a clone of Chilpa}"
git checkout --quiet 67dfb086
for p in "$here"/patches/*.patch; do
    [ "${SETUP_SKIP_LOCK:-0}" = 1 ] && [ "${p##*/}" = 0002-lock.patch ] && continue
    git apply "$p"
done
cp -r "$here/chiltuipa" crates/chiltuipa
cp -r "$here/chilpa-copies" crates/chilpa-copies
cp -r "$here/chilpa-ban" crates/chilpa-ban
cp -r "$here/chilpa-open" crates/chilpa-open
cp -r "$here/chilpa-media" crates/chilpa-media
cp -r "$here/chilpa-playlists" crates/chilpa-playlists
cp -r "$here/chilpa-mouse" crates/chilpa-mouse
cp -r "$here/chilpa-ratings" crates/chilpa-ratings
cp -r "$here/chilpa-timers" crates/chilpa-timers
cp -r "$here/chilpa-rank" crates/chilpa-rank
cp -r "$here/chilpa-silent" crates/chilpa-silent
cp -r "$here/chilpa-remote" crates/chilpa-remote
cp -r "$here/chilpa-outputs" crates/chilpa-outputs
cp -r "$here/chilpa-tui-outputs" crates/chilpa-tui-outputs
cp -r "$here/chilpa-settings" crates/chilpa-settings
cp -r "$here/chilpa-tui-settings" crates/chilpa-tui-settings
cp -r "$here/chilpa-lyricview" crates/chilpa-lyricview
cp -r "$here/chilpa-plugins" crates/chilpa-plugins
cp -r "$here/chilpa-tui-plugins" crates/chilpa-tui-plugins
cp -r "$here/chilpa-home" crates/chilpa-home
cp -r "$here/chilpa-mix" crates/chilpa-mix
cp -r "$here/chilpa-info" crates/chilpa-info
cp -r "$here/chilpa-serverlist" crates/chilpa-serverlist
cp -r "$here/chilpa-tui-serverlist" crates/chilpa-tui-serverlist
cp -r "$here/chilpa-tui-player" crates/chilpa-tui-player
echo "ready: cargo build --release -p chiltuipa"
