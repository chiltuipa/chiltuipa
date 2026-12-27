# Builds the program on the oldest glibc of the systems it has to run on: AlmaLinux 9 (glibc 2.34, the same as
# RHEL 9 and Rocky 9). The result runs on every newer system: Debian 12 (2.36), Ubuntu 22.04 (2.35), Mint 21,
# openSUSE Leap 15.6 (2.38), Arch. Its libraries are linked by name and found on the target system (see
# docs/releasing.md); the headers are those of CRB's pipewire-devel (1.4: the build needs 1.0 or newer).
FROM docker.io/library/almalinux:9
RUN dnf -y install dnf-plugins-core && dnf config-manager --set-enabled crb \
 && dnf -y install --setopt=install_weak_deps=False gcc gcc-c++ clang clang-devel cmake nasm pkgconf-pkg-config make perl-core git-core binutils tar gzip xz ca-certificates \
    alsa-lib-devel pulseaudio-libs-devel pipewire-devel pipewire-jack-audio-connection-kit-devel dbus-devel openssl-devel sqlite-devel \
 && dnf clean all
ARG RUST=1.100.0
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain $RUST && rustc --version
