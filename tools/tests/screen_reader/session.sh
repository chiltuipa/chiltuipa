#!/bin/bash
# Runs INSIDE the container, under dbus-run-session. Starts the display, the
# accessibility bus, speech-dispatcher with a file output, Orca and a VTE
# terminal running chiltuipa. Then it waits; the driver sends keys with
# xdotool and reads /run/bench/speech.log.
set -u
mkdir -p /run/bench /run/bench/speechd /run/bench/home
export HOME=/run/bench/home XDG_RUNTIME_DIR=/run/bench/xdg DISPLAY=:99
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/speech-dispatcher"
cp /bench/conf/speechd.conf "$HOME/.config/speech-dispatcher/speechd.conf"
printf "pcm.!default { type null }\nctl.!default { type null }\n" > "$HOME/.asoundrc"
: > /run/bench/speech.log
export GSETTINGS_BACKEND=keyfile
export GTK_MODULES='' NO_AT_BRIDGE=0 GTK_A11Y=atspi LANG=C.UTF-8
Xvfb :99 -screen 0 1280x800x24 >/run/bench/xvfb.log 2>&1 &
# A busy machine can take longer than any fixed time: the terminal would find no display and the bench no terminal.
for _ in $(seq 300); do [ -S /tmp/.X11-unix/X99 ] && break; sleep 0.1; done
/usr/libexec/at-spi-bus-launcher --launch-immediately >/run/bench/atspi.log 2>&1 &
sleep 1
gsettings set org.gnome.desktop.interface toolkit-accessibility true 2>/dev/null
gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true 2>/dev/null
speech-dispatcher -d >/run/bench/speechd.log 2>&1 || true
for k in key-echo character-echo word-echo sentence-echo alphabetic-keys numeric-keys punctuation-keys space modifier-keys function-keys action-keys navigation-keys diacritical-keys; do
  gsettings set org.gnome.Orca.TypingEcho:/org/gnome/orca/default/typing-echo/ $k false
done
orca --replace --debug-file=/run/bench/orca-debug.txt >/run/bench/orca.log 2>&1 &
sleep 4
mkdir -p /run/bench/prof/music
export XDG_CONFIG_HOME=/run/bench/prof/config XDG_DATA_HOME=/run/bench/prof/data XDG_CACHE_HOME=/run/bench/prof/cache CHILPA_DEV=1
# Three plugins that do nothing, for the plugins page.
for id in first second third; do
  mkdir -p "$XDG_DATA_HOME/chilpa/plugins/app.example.$id"
  printf '{"id":"app.example.%s","name":"Bench %s","version":"1.0.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{"type":"register_source"}]}' "$id" "$id" > "$XDG_DATA_HOME/chilpa/plugins/app.example.$id/manifest.json"
done
# Two sources that answer a search, for "Sources in a search" (sources.sh).
[ -z "${BENCH_SOURCES:-}" ] || for id in quartz sunwave; do
  folder="$XDG_DATA_HOME/chilpa/plugins/app.example.$id"; mkdir -p "$folder"
  printf '{"id":"app.example.%s","name":"Bench %s","version":"1.0.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{"type":"register_source"},{"type":"register_panel"}]}' "$id" "$id" > "$folder/manifest.json"
  sed "s/@NAME@/Bench $id/; s/@TITLE@/Morning ${id^}/g" /bench/conf/source-plugin.sh > "$folder/plugin"; chmod 755 "$folder/plugin"
done
# A sound server with one sink that can be removed, only for the scenario "B4 the output went away" (BENCH_PIPEWIRE=1).
# Other scenarios must find no sound device at all (the outputs page).
if [ -n "${BENCH_PIPEWIRE:-}" ]; then
  pipewire >/run/bench/pipewire.log 2>&1 &
  sleep 1
  wireplumber >/run/bench/wireplumber.log 2>&1 &
  pipewire-pulse >/run/bench/pipewire-pulse.log 2>&1 &
  sleep 2
  pactl load-module module-null-sink sink_name=bench sink_properties=device.description=Bench >/run/bench/sink.id 2>>/run/bench/pipewire.log
  # A second sink stays: it is the default and gives the graph its clock, so a song on "bench" runs while bench is there
  # (with one sink the song stood at 0:00), and the default is somewhere to go when bench is removed.
  pactl load-module module-null-sink sink_name=keep sink_properties=device.description=Keep >>/run/bench/sink.id 2>>/run/bench/pipewire.log
  pactl set-default-sink keep
fi
# The system's output leads to a sound card that is not there, so a song played to it ends in the error a person gets when a
# device is gone, whatever sound cards the host has (the end of scenarios.sh). Only for chiltuipa: what started above keeps "null".
[ -n "${BENCH_PIPEWIRE:-}" ] || printf "pcm.!default { type hw card 9 }\nctl.!default { type hw card 9 }\n" > "$HOME/.asoundrc"
# The file output takes as long as the music does, so there is time to pause it.
export CHILPA_CAPTURE_REALTIME=1
xfce4-terminal --disable-server --geometry=100x30 -e "${BENCH_CMD:-/opt/chiltuipa --art ${BENCH_ART:-off} --add /music --output file:/run/bench/capture --log /run/bench/chiltuipa.log}" >/run/bench/term.log 2>&1 &
echo "export DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS DISPLAY=:99 HOME=$HOME XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" > /run/bench/env
echo ready > /run/bench/ready
wait
