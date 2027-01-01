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
dj_models_opt=""
if [ -d /out/dj-models/models ] && [ -n "$(ls -A /out/dj-models/models 2>/dev/null)" ]; then
    mkdir -p "$stage/dj-models/models" "$stage/dj-models/licenses"
    cp -a /out/dj-models/models/. "$stage/dj-models/models/"
    [ -d /out/dj-models/licenses ] && cp -a /out/dj-models/licenses/. "$stage/dj-models/licenses/"
    dj_models_opt="--with dj_models"
elif [ "${CHILTUIPA_RELEASE:-0}" = 1 ]; then
    echo "rpm.sh: CHILTUIPA_RELEASE=1 requires staged DJ models in /out/dj-models/models" >&2
    exit 1
else
    echo "NOTICE: chiltuipa-dj-models skipped (no DJ models staged in /out/dj-models/models)." >&2
fi
rpmbuild -bb --with prebuilt $dj_models_opt --define "_topdir /tmp/rpmbuild" --define "_sourcedir $stage" --define "dist %{nil}" --define "pkg_version $RPM_VERSION" --define "pkg_release $RELEASE" \
  --define "crate_licenses $(cat /out/licenses/expression.txt)" /packaging/rpm/chiltuipa.spec
cp "/tmp/rpmbuild/RPMS/$PKG_ARCH/chiltuipa-$RPM_VERSION-$RELEASE.$PKG_ARCH.rpm" "/out/$RPM_FILE"
if [ -n "$dj_models_opt" ]; then
    cp "/tmp/rpmbuild/RPMS/noarch/chiltuipa-dj-models-$RPM_VERSION-$RELEASE.noarch.rpm" "/out/chiltuipa-dj-models-$RPM_VERSION-$RELEASE.noarch.rpm"
fi
rpm -qp --requires "/out/$RPM_FILE"
rpmlint "/out/$RPM_FILE" || true
