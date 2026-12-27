#!/bin/sh
# Fails unless the finish-args of the Flatpak manifest are exactly the expected
# list: a permission that is lost (the network for servers, radio and streaming
# plugins; the sound card reservation) or one that is added both fail it.
set -eu
manifest=$(dirname "$0")/../../packaging/flatpak/io.github.chiltuipa.Chiltuipa.yml
expected='  - --socket=pulseaudio
  - --filesystem=xdg-run/pipewire-0:ro
  - --device=all
  - --share=network
  - --own-name=org.freedesktop.ReserveDevice1.*
  - --filesystem=xdg-music:ro'
found=$(awk '/^finish-args:/ {on=1; next} on && /^[^ ]/ {on=0} on && /^  - / {print}' "$manifest")
if [ "$found" != "$expected" ]; then
    echo "finish-args of $manifest differ from the expected list" >&2
    printf 'expected:\n%s\nfound:\n%s\n' "$expected" "$found" >&2
    exit 1
fi
echo "flatpak permissions are as expected"
