#!/bin/sh
# /usr/bin/chiltuipa of the packages for systems whose own libraries are too old (RHEL, AlmaLinux and Rocky 9: SQLite
# 3.34; Ubuntu 22.04 and Linux Mint 21: SQLite 3.37 and PipeWire 0.3.48). The program is in /usr/lib/chiltuipa; the
# libraries in that folder are private to it: they are found through this script only, and nothing of the system is
# replaced. Sound (ALSA, PulseAudio, PipeWire), D-Bus and OpenSSL are the system's own.
lib=/usr/lib/chiltuipa
bin=$lib/chiltuipa
LD_LIBRARY_PATH="$lib/sqlite${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"; export LD_LIBRARY_PATH
# A PipeWire older than 0.3.50 lacks functions the program calls. Then, and only then, the private client library
# (which talks to older servers) is used, with its own plugins. A system with a new enough PipeWire is never touched.
if [ -d "$lib/pipewire" ] && ldd -r "$bin" 2>&1 | grep -q "undefined symbol: pw_"; then
    LD_LIBRARY_PATH="$lib/pipewire:$LD_LIBRARY_PATH"
    SPA_PLUGIN_DIR=$lib/pipewire/spa-0.2 PIPEWIRE_MODULE_DIR=$lib/pipewire/pipewire-0.3 PIPEWIRE_CONFIG_DIR=$lib/pipewire/config
    export LD_LIBRARY_PATH SPA_PLUGIN_DIR PIPEWIRE_MODULE_DIR PIPEWIRE_CONFIG_DIR
fi
exec "$bin" "$@"
