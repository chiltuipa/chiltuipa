#!/bin/sh
# In the AlmaLinux 9 container (old.Containerfile): the program, built on the oldest glibc. The deb, the plain
# archive and the AppImage are made from this one file (deb.sh, appimage.sh), so all three run on the same systems.
set -eu
. /packaging/version.sh
cd /src
export RUSTFLAGS="--remap-path-prefix=/src=. --remap-path-prefix=/cargo=/cargo"
cargo build --release --locked -p chiltuipa -j "$JOBS"
mkdir -p /out/old
install -m755 /target/release/chiltuipa /out/old/chiltuipa
strip --strip-unneeded /out/old/chiltuipa
f=/out/old/chiltuipa
echo "glibc symbols, highest: $(objdump -T $f | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
echo "OpenSSL symbol versions: $(objdump -T $f | grep -oE 'OPENSSL_[0-9]+\.[0-9.]+' | sort -uV | tr '\n' ' ')"
echo "libraries by name:"; readelf -d $f | grep NEEDED
# The rules of the release: nothing newer than glibc 2.34 and OpenSSL 3.0, or the build stops.
top=$(objdump -T $f | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
[ "$(printf '%s\n2.34\n' "$top" | sort -V | tail -1)" = 2.34 ] || { echo "FAIL: needs glibc $top, more than 2.34"; exit 1; }
if objdump -T $f | grep -oE 'OPENSSL_[0-9]+\.[0-9.]+' | sort -u | grep -v '^OPENSSL_3\.0\.0$' | grep -q .; then echo "FAIL: needs an OpenSSL symbol newer than 3.0.0"; exit 1; fi
