# Builds the rpm and the licence list, and makes the synthetic library.
FROM registry.fedoraproject.org/fedora:45
RUN dnf -y install --setopt=install_weak_deps=False rust cargo gcc gcc-c++ clang clang-devel cmake nasm pkgconf-pkg-config alsa-lib-devel jack-audio-connection-kit-devel pulseaudio-libs-devel pipewire-devel dbus-devel openssl-devel sqlite-devel make perl-core git-core jq rpm-build rpmlint desktop-file-utils binutils \
 && dnf clean all && rustc --version
RUN CARGO_HOME=/opt/cargo-tools cargo install cargo-about --locked --features cli --root /usr/local && rm -rf /opt/cargo-tools && cargo about --version
