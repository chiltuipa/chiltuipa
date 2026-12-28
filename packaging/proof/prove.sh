#!/bin/sh
# Runs inside a fresh container of the target system. Mounted:
#   /pkg      the folder with the packages (read only)
#   /library  the synthetic library (read only)
#   /proof    this folder (read only)
# Arguments: rpm | deb | flatpak
# Installs the package with the system's own tool, runs chiltuipa in tmux,
# plays one track to the file output, compares the first samples with the
# file, quits, removes the package and looks for what is left.
set -u
kind=$1
. /packaging/version.sh
root=/tmp/proofroot; [ "$1" = flatpak ] && root=/mnt/proofroot
fail=0
say() { printf '\n== %s\n' "$*"; }
ok() { printf 'PASS: %s\n' "$*"; }
bad() { printf 'FAIL: %s\n' "$*"; fail=1; }
snapshot() { find / -xdev \( -path /proc -o -path /sys -o -path /tmp -o -path /pkg -o -path /library -o -path /proof \) -prune -o -print 2>/dev/null | sort > "$1"; }

say "system"
. /etc/os-release; echo "$PRETTY_NAME"; ldd --version | head -1

say "tools for the test (tmux)"
# The family of the system decides the tools: apt, dnf, zypper or pacman.
if command -v apt-get >/dev/null 2>&1; then fam=apt; elif command -v dnf >/dev/null 2>&1; then fam=dnf; elif command -v zypper >/dev/null 2>&1; then fam=zypper; elif command -v pacman >/dev/null 2>&1; then fam=pacman; else fam=none; fi
pick() { for p in "$@"; do apt-cache show "$p" >/dev/null 2>&1 && { echo "$p"; return; }; done; echo "$1"; }
case $fam in
  apt) apt-get update -qq >/dev/null 2>&1; export DEBIAN_FRONTEND=noninteractive; apt-get -y -qq install tmux diffutils ca-certificates bubblewrap >/dev/null 2>&1 && ok "tmux installed" || bad "tmux" ;;
  dnf) extra=; [ "$kind" = flatpak ] && extra=flatpak; dnf -y -q install tmux diffutils bubblewrap $extra >/dev/null 2>&1 && ok "tmux installed" || bad "tmux" ;;
  zypper) zypper -q --non-interactive install tmux diffutils tar gzip bubblewrap >/dev/null 2>&1 && ok "tmux installed" || bad "tmux" ;;
  pacman) pacman -Syu --noconfirm --needed tmux diffutils bubblewrap >/dev/null 2>&1 && ok "tmux installed" || bad "tmux" ;;
esac
# The sound and D-Bus libraries a tar or an AppImage finds on the system (the packages bring them by themselves).
# OpenSSL and SQLite are installed too for the tar; the AppImage carries a fallback of both, so not for it.
libs() { # with-ssl-and-sqlite or audio-only
  case $fam in
    apt) set -- $(pick libasound2t64 libasound2) $(pick libpipewire-0.3-0t64 libpipewire-0.3-0) libpulse0 libdbus-1-3 $([ "$1" = all ] && echo libsqlite3-0 $(pick libssl3t64 libssl3)); apt-get -y -qq install "$@" >/dev/null 2>&1 ;;
    dnf) a=$1; set -- alsa-lib dbus-libs pipewire-libs pulseaudio-libs $([ "$a" = all ] && echo sqlite-libs); dnf -y -q install "$@" >/dev/null 2>&1
         # Fedora 45 keeps OpenSSL 3 in openssl3-libs (its own is 4); everywhere else openssl-libs is OpenSSL 3.
         [ "$a" = all ] && { dnf -y -q install openssl3-libs >/dev/null 2>&1 || dnf -y -q install openssl-libs >/dev/null 2>&1; } ;;
    zypper) set -- libasound2 libpipewire-0_3-0 libpulse0 libdbus-1-3 $([ "$1" = all ] && echo libsqlite3-0 libopenssl3); zypper -q --non-interactive install "$@" >/dev/null 2>&1 ;;
    pacman) set -- alsa-lib libpipewire libpulse dbus $([ "$1" = all ] && echo sqlite openssl-3); pacman -Syu --noconfirm --needed "$@" >/dev/null 2>&1 ;;
  esac
}
rm -rf "$root"; mkdir -p "$root"
cp -r /library/music "$root/music"

say "install"
snapshot /tmp/before.txt
case $kind in
  rpm) case $fam in zypper) zypper --non-interactive --no-gpg-checks install --allow-unsigned-rpm /pkg/$RPM_FILE 2>&1 | tail -15 ;; *) dnf -y install /pkg/$RPM_FILE 2>&1 | tail -15 ;; esac; rpm -q chiltuipa && ok "rpm installed" || bad "install"
       rpm -ql chiltuipa; run="chiltuipa" ;;
  deb) apt-get -y install /pkg/$DEB_FILE 2>&1 | tail -15; dpkg -s chiltuipa | grep -E '^(Status|Version|Depends)' && ok "deb installed" || bad "install"
       dpkg -L chiltuipa; run="chiltuipa" ;;
  tar) tar -xzf "/pkg/$TAR_FILE" -C /opt; tardir=/opt/$(tar -tzf "/pkg/$TAR_FILE" | head -1 | cut -d/ -f1); run=$tardir/chiltuipa
          echo "-- libraries missing before:"; ldd $run | grep "not found"
          libs all; echo "-- libraries missing after installing them:"; ldd $run | grep "not found" || ok "all libraries found"; snapshot /tmp/before.txt ;;
  aur) f=$(ls /pkg/chiltuipa-bin-*.pkg.tar.zst); pacman -U --noconfirm $f 2>&1 | tail -4; pacman -Q chiltuipa-bin && ok "chiltuipa-bin installed with pacman" || bad "install"; pacman -Ql chiltuipa-bin | head -30; run=chiltuipa ;;
  appimage) cp "/pkg/$APPIMAGE_FILE" /opt/; chmod +x "/opt/$APPIMAGE_FILE"; run=/opt/$APPIMAGE_FILE; ls -l $run
          libs audio; snapshot /tmp/before.txt; export APPIMAGE_EXTRACT_AND_RUN=1
          if [ -n "${AI_FUSE:-}" ]; then unset APPIMAGE_EXTRACT_AND_RUN; case $fam in apt) apt-get -y -qq install fuse3 >/dev/null 2>&1;; dnf) dnf -y -q install fuse3 >/dev/null 2>&1;; zypper) zypper -q --non-interactive install fuse3 >/dev/null 2>&1;; pacman) pacman -S --noconfirm --needed fuse3 >/dev/null 2>&1;; esac; ls -l /dev/fuse; fi
          ok "AppImage in place (${AI_FUSE:+FUSE}${AI_FUSE:-extract-and-run})" ;;
  flatpak) flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
       flatpak install --user -y --noninteractive --bundle /pkg/$FLATPAK_FILE 2>&1 | tail -15
       flatpak info --user io.github.chiltuipa.Chiltuipa | head -12 && ok "flatpak installed" || bad "install"
       flatpak info --user --show-permissions io.github.chiltuipa.Chiltuipa
       run="flatpak run --filesystem=$root --env=DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null --env=CHILPA_DEV=1 --env=CHILPA_CAPTURE_REALTIME=1 --env=TMPDIR=$root io.github.chiltuipa.Chiltuipa" ;;
esac
export TERM=xterm-256color TMUX_TMPDIR=/tmp


say "desktop entry and icon (the lock screen and media widget look them up by the name io.github.chiltuipa.Chiltuipa)"
id=io.github.chiltuipa.Chiltuipa
case $kind in
  flatpak) inapp() { flatpak run --command=sh $id -c "$1"; } ;;
  rpm|deb|aur) inapp() { sh -c "$1"; } ;;
  *) inapp() { return 0; } ;;
esac
case $kind in
  rpm|deb|aur)
    zsh=/usr/share/zsh/site-functions; [ $kind = deb ] && zsh=/usr/share/zsh/vendor-completions
    # Asked of the package: container images often leave manual pages out when they install (nodocs, path-exclude).
    { rpm -ql chiltuipa || dpkg -L chiltuipa || pacman -Ql chiltuipa-bin | cut -d" " -f2; } 2>/dev/null | grep -q "^/usr/share/man/man1/chiltuipa\.1" && ok "manual page in the package" || bad "manual page missing"
    for f in /usr/share/bash-completion/completions/chiltuipa $zsh/_chiltuipa /usr/share/fish/vendor_completions.d/chiltuipa.fish; do [ -s "$f" ] && ok "$f installed" || bad "$f missing"; done ;;
esac
case $kind in
  rpm|deb|flatpak|aur)
    if [ $kind = flatpak ]; then base=/app/share; else base=/usr/share; fi
    inapp "test -f $base/applications/$id.desktop" && ok "$id.desktop installed" || bad "$id.desktop missing"
    inapp "grep -qx 'Terminal=true' $base/applications/$id.desktop && grep -qx 'Icon=$id' $base/applications/$id.desktop" && ok "desktop file: Terminal=true, Icon=$id" || bad "desktop file content"
    if [ $kind = flatpak ]; then exp=$HOME/.local/share/flatpak/exports/share; else exp=$base; fi
    if command -v desktop-file-validate >/dev/null 2>&1; then desktop-file-validate $exp/applications/$id.desktop && ok "desktop-file-validate" || bad "desktop-file-validate"; fi
    if command -v appstreamcli >/dev/null 2>&1 && [ -f $exp/metainfo/$id.metainfo.xml ]; then appstreamcli validate --no-net $exp/metainfo/$id.metainfo.xml && ok "appstreamcli validate" || bad "appstreamcli validate"; fi
    inapp "test -s $base/icons/hicolor/scalable/apps/$id.svg" && ok "scalable icon installed" || bad "scalable icon missing"
    for s in 16 32 48 64 128 256; do
      inapp "test -s $base/icons/hicolor/${s}x${s}/apps/$id.png" && ok "icon ${s}x${s}" || bad "icon ${s}x${s} missing"
    done ;;
esac

say "plugin sandbox (the program uses the system's /usr/bin/bwrap)"
# /bin, /lib and /lib64 are links into /usr on most systems and real folders on some (openSUSE Leap): the same in the sandbox.
roots=; for d in bin lib lib64; do [ -e /$d ] || continue; if [ -L /$d ]; then roots="$roots --symlink $(readlink /$d) /$d"; else roots="$roots --ro-bind /$d /$d"; fi; done
if [ ! -x /usr/bin/bwrap ]; then echo "NOT TRIED: no bubblewrap package here"
elif /usr/bin/bwrap --unshare-all --die-with-parent --ro-bind /usr /usr $roots --proc /proc --dev /dev /usr/bin/bwrap --version 2>/tmp/bwrap.err >/dev/null; then ok "bwrap starts a sandbox (plugins can run)"
else echo "NOT TRIED: this container does not let bwrap make a sandbox: $(head -c 200 /tmp/bwrap.err)"; fi


# The guards of the AppImage start (AppRun): the sentence for a missing library, and no use of a planted folder.
if [ $kind = appimage ]; then
  say "AppImage: a missing library gives a clear sentence; a folder planted in /tmp is never used"
  lib=$(ldconfig -p | sed -n 's/.*libasound\.so\.2 .*=> //p' | head -1); lib=$(readlink -f "$lib")
  mv "$lib" "$lib.hidden"
  out=$(env -u XDG_RUNTIME_DIR APPIMAGE_EXTRACT_AND_RUN=1 "$run" --version 2>&1); rc=$?
  [ $rc = 127 ] && echo "$out" | grep -q "chiltuipa cannot start: this system lacks libasound.so.2" && echo "$out" | grep -q "^Install them: " && ok "missing libasound: exit 127 and the sentence: $(echo "$out" | head -1 | cut -c1-90)" || { bad "missing library: status $rc, text: $out"; }
  # planted: the folder the old AppRun used, world writable, with a library of the same name in it
  pl=/tmp/chiltuipa-appimage-$(id -u); mkdir -p $pl; chmod 777 $pl; cp "$lib.hidden" $pl/libasound.so.2
  out=$(env -u XDG_RUNTIME_DIR APPIMAGE_EXTRACT_AND_RUN=1 "$run" --version 2>&1); rc=$?
  [ $rc = 127 ] && ok "planted folder $pl not used (still exit 127)" || bad "planted library was used: status $rc: $out"
  ls -d /tmp/chiltuipa-appimage.* 2>/dev/null && bad "a private folder was left behind" || ok "no private folder left behind"
  # variables of the caller's environment (dir, chiltuipa_priv) are never used and never deleted
  mkdir -p /tmp/precious; echo keep > /tmp/precious/file
  out=$(env -u XDG_RUNTIME_DIR dir=/tmp/precious chiltuipa_priv=/tmp/precious APPIMAGE_EXTRACT_AND_RUN=1 "$run" --version 2>&1); rc=$?
  [ $rc = 127 ] && [ "$(cat /tmp/precious/file 2>/dev/null)" = keep ] && ok "a folder named by dir= or chiltuipa_priv= in the environment is left alone" || bad "the caller's folder was used or removed (status $rc)"
  rm -rf /tmp/precious
  (cd /tmp && APPIMAGE_EXTRACT_AND_RUN=1 "$run" --appimage-extract >/dev/null 2>&1)
  out=$(env -u XDG_RUNTIME_DIR TMPDIR=/proc/nowhere /tmp/squashfs-root/AppRun --version 2>&1); rc=$?; rm -rf /tmp/squashfs-root
  [ $rc = 126 ] && echo "$out" | grep -q "could not make a private folder" && ok "no safe folder: exit 126 and a sentence" || bad "unsafe folder case: status $rc: $out"
  rm -rf $pl; mv "$lib.hidden" "$lib"
  ldd "$run" >/dev/null 2>&1; true
fi
say "version and probe"
echo "PipeWire client library on this system: $(readlink -f $(ldconfig -p 2>/dev/null | sed -n "s/.*libpipewire-0.3.so.0 .*=> //p" | head -1) 2>/dev/null)"
case $kind in flatpak) flatpak run io.github.chiltuipa.Chiltuipa --version ;; *) ${run:-chiltuipa} --version ;; esac | tee "$root/version.out"
grep -q '^chiltuipa [0-9]' "$root/version.out" && ok "--version printed" || bad "--version"
want="chiltuipa $PKG_VERSION (${EXPECT_COMMIT:-$PKG_COMMIT})"
grep -qxF "$want" "$root/version.out" && ok "--version says: $want" || bad "--version is not: $want"
grep -qxF "$want" "$root/version.out" || { echo "RESULT: FAIL ($kind): the program does not start, so nothing after this was tried"; exit 1; }
tmux -f /dev/null kill-server 2>/dev/null
tmux -f /dev/null new-session -d -s probe -x 80 -y 24 "set -m; $run --probe > $root/probe.out 2>&1; echo done >> $root/probe.out; sleep 30"
i=0; while ! grep -q '^done' "$root/probe.out" 2>/dev/null && [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done
cat "$root/probe.out"
grep -q 'every_key=' "$root/probe.out" && ok "--probe answered" || bad "--probe"
tmux kill-server 2>/dev/null

say "play to the file output in tmux"
if [ $kind = flatpak ]; then
  # set -m: as from a shell. Without it flatpak 1.18.6 leaves its sandbox in the background, where the keyboard cannot be read.
  cmd="set -m; $run --output file:capture --log $root/log \"$root/music/Anna Bell/Morning Field/1 Dew.wav\"; echo left with \$?; sleep 60"
else
  cmd="env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME=$root/config XDG_DATA_HOME=$root/data XDG_CACHE_HOME=$root/cache TMPDIR=$root $run --output file:capture --log $root/log \"$root/music/Anna Bell/Morning Field/1 Dew.wav\"; echo left with \$?; sleep 60"
fi
T="tmux -S $root/tmux -f /dev/null"
$T new-session -d -s chilpa -x 80 -y 24 "$cmd"
waitfor() { i=0; while ! $T capture-pane -p -t chilpa | grep -q -- "$1" && [ $i -lt 400 ]; do sleep 0.2; i=$((i+1)); done
  $T capture-pane -p -t chilpa | grep -q -- "$1" && ok "screen shows: $1" || { bad "never saw: $1"; $T capture-pane -p -t chilpa; echo "-- log:"; tail -n 15 $root/log 2>&1; }; }
# A song given on the command line opens without a library to read; the home page of a library has a cursor that arrives late.
waitfor "Dew"
sleep 2; $T send-keys -t chilpa Enter; waitfor "0:03"
$T send-keys -t chilpa Space
$T capture-pane -p -t chilpa > $root/screen.txt; cat $root/screen.txt
sleep 0.5
$T send-keys -t chilpa C-q
waitfor "left with 0"
$T kill-server 2>/dev/null

say "compare the first samples"
cap=$root/chilpa-capture.raw
wav="$root/music/Anna Bell/Morning Field/1 Dew.wav"
ls -l "$cap" 2>&1
n=$((2*44100*4))
off=$(( $(grep -obUa data "$wav" | head -1 | cut -d: -f1) + 8 ))
if [ -f "$cap" ] && [ "$(stat -c %s "$cap")" -gt $n ] && cmp -n $n -i 0:$off "$cap" "$wav"; then ok "first $n bytes (2 s) identical to the file"; else bad "samples differ or are missing"; fi
grep -q "first frame after" "$root/log" && ok "log has first frame" || bad "log"

say "remove"
case $kind in
  rpm) case $fam in zypper) zypper --non-interactive remove chiltuipa 2>&1 | tail -3 ;; *) dnf -y remove chiltuipa 2>&1 | tail -5 ;; esac; rpm -q chiltuipa >/dev/null 2>&1 && bad "still installed" || ok "removed" ;;
  deb) apt-get -y purge chiltuipa 2>&1 | tail -3; apt-get -y autoremove --purge 2>&1 | tail -2; dpkg -s chiltuipa >/dev/null 2>&1 && bad "still installed" || ok "removed" ;;
  aur) pacman -Rns --noconfirm chiltuipa-bin 2>&1 | tail -3; pacman -Q chiltuipa-bin >/dev/null 2>&1 && bad "still installed" || ok "removed" ;;
  tar) rm -rf "$tardir"; ok "removed (deleted the folder)" ;;
  appimage) rm -f "$run"; rm -rf /tmp/appimage_extracted_* /tmp/.mount_* "${XDG_RUNTIME_DIR:-/tmp}"/chiltuipa-appimage-*; ok "removed (deleted the file)" ;;
  flatpak) flatpak uninstall --user -y --noninteractive io.github.chiltuipa.Chiltuipa 2>&1 | tail -5; flatpak list --user --app | grep -q Chiltuipa && bad "still installed" || ok "removed" ;;
esac
snapshot /tmp/after.txt
say "leftovers (files only in the after list, outside package manager and cache folders)"
left=$(comm -13 /tmp/before.txt /tmp/after.txt | grep -Ev '(^/usr/share/mime/|/__pycache__/|\.pyc$|gschemas\.compiled$|icon-theme\.cache$|/ld\.so\.cache$)|^/(var/(cache|log|lib/(dnf|rpm|apt|dpkg|flatpak|systemd|zypp|pacman))|root/\.(cache|local/share/flatpak)|run|etc/ld\.so\.cache|etc/[a-z]+-$|etc/rc[0-9S]\.d/|var/lib/dbus/machine-id|usr/lib/sysimage|etc/systemd/)')
leftfiles=$(printf "%s\n" "$left" | while IFS= read -r p; do [ -d "$p" ] || echo "$p"; done)
leftdirs=$(printf "%s\n" "$left" | while IFS= read -r p; do [ -d "$p" ] && echo "$p"; done)
# Files that another installed package owns are that package's, not ours.
owner() { case $fam in apt) { dpkg -S "$1" || dpkg -S "${1#/usr}"; } 2>/dev/null | head -1 | sed "s/:.*//" ;; dnf|zypper) rpm -qf "$1" 2>/dev/null | grep -v "not owned" | head -1 ;; pacman) pacman -Qqo "$1" 2>/dev/null | head -1 ;; esac; }
owned=$(printf "%s\n" "$leftfiles" | while IFS= read -r p; do owner "$p"; done | sort | uniq -c)
[ -n "$owned" ] && { echo "left files owned by other installed packages (not ours):"; echo "$owned"; }
leftfiles=$(printf "%s\n" "$leftfiles" | while IFS= read -r p; do [ -n "$(owner "$p")" ] || echo "$p"; done)
[ -n "$leftdirs" ] && { echo "folders left behind (a dependency's, or ours if the path says chilpa):"; echo "$leftdirs"; }
if [ -z "$leftfiles" ] && ! echo "$leftdirs" | grep -qi chilpa; then ok "no file and no chilpa folder left"; else echo "$leftfiles"; bad "leftovers listed above"; fi
echo; [ $fail = 0 ] && echo "RESULT: PASS ($kind)" || echo "RESULT: FAIL ($kind)"
exit $fail
