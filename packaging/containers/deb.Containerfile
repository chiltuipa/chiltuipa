# Makes the deb and the plain archive from the program that old.sh built on AlmaLinux 9 (glibc 2.34): only
# dpkg-dev and lintian are here, no compiler. The libraries are those the program is linked to, so that it can
# print its manual page and completions.
FROM docker.io/library/ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get -y install --no-install-recommends ca-certificates perl dpkg-dev lintian binutils libasound2t64 libpipewire-0.3-0t64 libpulse0 libdbus-1-3 libsqlite3-0 libssl3t64 && rm -rf /var/lib/apt/lists/*
