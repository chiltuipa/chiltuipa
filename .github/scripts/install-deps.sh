#!/bin/bash
# The system libraries chilpa-api's sound outputs are built against (Ubuntu 24.04, x86-64).
set -euo pipefail
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
    cmake nasm clang libclang-dev tmux pkg-config libasound2-dev libpulse-dev libpipewire-0.3-dev \
    libdbus-1-dev dbus dbus-bin libssl-dev libsqlite3-dev sqlite3 libjack-jackd2-dev bubblewrap
# Chilpa's plugin sandbox needs unprivileged user namespaces, which Ubuntu 24.04
# restricts by default (AppArmor). The tests of the plugin sources need them.
sudo sysctl -q -w kernel.apparmor_restrict_unprivileged_userns=0 || true
