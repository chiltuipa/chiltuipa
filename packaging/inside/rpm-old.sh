#!/bin/sh
# In the Fedora builder (it has rpmbuild): the two rpms made from the program of old.sh (AlmaLinux 9, glibc 2.34), after
# private.sh. The same spec file as the Fedora rpm, with --with prebuilt:
#   generic  for every rpm system new enough on its own: RHEL, AlmaLinux, Rocky 10, openSUSE Leap and Tumbleweed
#            (dependencies by each system's own name: libraries by soname, SQLite as "sqlite-libs or libsqlite3-0")
#   rhel9    --with legacy: for RHEL, AlmaLinux, Rocky 9, which bring their own SQLite in /usr/lib/chiltuipa
set -eu
. /packaging/version.sh
for variant in generic rhel9; do
    stage=/tmp/stage-$variant; rm -rf $stage /tmp/rpmbuild-$variant; mkdir -p $stage
    cp /out/old/chiltuipa $stage/
    cp /out/licenses/LICENSE /out/licenses/LICENSE.chilpa /out/licenses/THIRD-PARTY-LICENSES.txt $stage/
    cp /repo/README.md $stage/
    cp /packaging/desktop/io.github.chiltuipa.Chiltuipa.desktop /packaging/desktop/io.github.chiltuipa.Chiltuipa.svg $stage/
    for s in 16 32 48 64 128 256; do cp /packaging/desktop/icons/$s.png $stage/icon-$s.png; done
    cp /out/private/share/chiltuipa.1 /out/private/share/chiltuipa.bash /out/private/share/chiltuipa.zsh /out/private/share/chiltuipa.fish $stage/
    with=; if [ $variant = rhel9 ]; then
        with="--with legacy"
        cp /packaging/legacy/chiltuipa.sh $stage/chiltuipa-legacy.sh; cp /out/private/sqlite/libsqlite3.so.0 $stage/
        # the licence texts of the private library go with the licences
        cat /out/private/licenses/README >> $stage/THIRD-PARTY-LICENSES.txt
    fi
    dj_models_opt=""
    if [ "$variant" = generic ]; then
        if [ -d /out/dj-models/models ] && [ -n "$(ls -A /out/dj-models/models 2>/dev/null)" ]; then
            mkdir -p "$stage/dj-models/models" "$stage/dj-models/licenses"
            cp -a /out/dj-models/models/. "$stage/dj-models/models/"
            [ -d /out/dj-models/licenses ] && cp -a /out/dj-models/licenses/. "$stage/dj-models/licenses/"
            dj_models_opt="--with dj_models"
        elif [ "${CHILTUIPA_RELEASE:-0}" = 1 ]; then
            echo "rpm-old.sh: CHILTUIPA_RELEASE=1 requires staged DJ models in /out/dj-models/models" >&2
            exit 1
        else
            echo "NOTICE: chiltuipa-dj-models skipped for $variant (no DJ models staged in /out/dj-models/models)." >&2
        fi
    fi
    rpmbuild -bb --with prebuilt $with $dj_models_opt --define "_topdir /tmp/rpmbuild-$variant" --define "_sourcedir $stage" --define "dist .$variant" --define "no_copr_repo 1" \
      --define "pkg_version $RPM_VERSION" --define "pkg_release $RELEASE" --define "crate_licenses $(cat /out/licenses/expression.txt)" \
      /packaging/rpm/chiltuipa.spec
    want=$RPM_GENERIC_FILE; [ $variant = rhel9 ] && want=$RPM_RHEL9_FILE
    cp /tmp/rpmbuild-$variant/RPMS/x86_64/*.rpm "/out/$want"
    if [ -n "$dj_models_opt" ]; then
        cp /tmp/rpmbuild-$variant/RPMS/noarch/chiltuipa-dj-models-*.noarch.rpm "/out/"
    fi
    echo "== $want"; rpm -qp --requires "/out/$want" | sort -u; rpm -qp --provides "/out/$want"
done
