FROM registry.fedoraproject.org/fedora:45
RUN dnf -y install --setopt=install_weak_deps=False rust cargo clippy rustfmt gcc gcc-c++ clang clang-devel cmake nasm pkgconf-pkg-config alsa-lib-devel jack-audio-connection-kit-devel pulseaudio-libs-devel pipewire-devel dbus-devel openssl-devel sqlite-devel make perl-core \
 git-core ffmpeg-free python3 python3-pillow python3-numpy python3-mutagen tmux procps-ng strace \
 xorg-x11-server-Xvfb xdotool ImageMagick kitty xterm foot xfce4-terminal vte291-devel mesa-dri-drivers mesa-libGL dejavu-sans-mono-fonts google-noto-sans-mono-fonts dbus-daemon && dnf clean all && rustc --version && rpm -q vte291 kitty xterm foot
