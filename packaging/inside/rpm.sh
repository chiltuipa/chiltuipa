#!/bin/sh
# In the builder: the program and the rpm.
set -eu
. /packaging/version.sh
cd /src
export RUSTFLAGS="--remap-path-prefix=/src=. --remap-path-prefix=/cargo=/cargo"
cargo build --release --locked -p chiltuipa -j "$JOBS"
stage=/tmp/stage
rm -rf $stage /tmp/rpmbuild; mkdir -p $stage
cp /target/release/chiltuipa $stage/
cp /out/licenses/LICENSE /out/licenses/LICENSE.chilpa /out/licenses/THIRD-PARTY-LICENSES.txt $stage/
cp /repo/README.md $stage/
cp /packaging/desktop/io.github.chiltuipa.Chiltuipa.desktop /packaging/desktop/io.github.chiltuipa.Chiltuipa.svg $stage/
for s in 16 32 48 64 128 256; do cp /packaging/desktop/icons/$s.png $stage/icon-$s.png; done
# Manual page and completions, made by the program itself (the spec installs them; a failing program stops here).
$stage/chiltuipa --man > $stage/chiltuipa.1
for sh in bash zsh fish; do $stage/chiltuipa --completion $sh > $stage/chiltuipa.$sh; done
rpmbuild -bb --with prebuilt --define "_topdir /tmp/rpmbuild" --define "_sourcedir $stage" --define "dist %{nil}" --define "pkg_version $RPM_VERSION" --define "pkg_release $RELEASE" \
  --define "crate_licenses $(cat /out/licenses/expression.txt)" /packaging/rpm/chiltuipa.spec
cp "/tmp/rpmbuild/RPMS/$PKG_ARCH/chiltuipa-$RPM_VERSION-$RELEASE.$PKG_ARCH.rpm" "/out/$RPM_FILE"
rpm -qp --requires "/out/$RPM_FILE"
rpmlint "/out/$RPM_FILE" || true
