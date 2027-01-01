#!/bin/sh
# Makes the source rpm of the commit checked out in the current folder.
#   .copr/srpm.sh OUTDIR SPEC
# The version is made by packaging/version.sh, the one place that makes it (0.1.N, 0.M.P~rcN, 0.M.P, 0.M.P.N).
set -eu
outdir=$1
spec=$2
# The commit count needs the whole history; COPR clones 500 commits deep.
# Tags decide the version: get them always (a shallow clone is made whole at the same time).
if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
    git fetch --quiet --unshallow --tags
else
    git fetch --quiet --tags 2>/dev/null || true
fi
if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
    echo "the clone is still shallow: the commit count would be wrong" >&2
    exit 1
fi
# The values come from the history of this clone, never from the environment.
unset PKG_VERSION PKG_COMMIT RELEASE
. packaging/version.sh
printf '%s\n' "$PKG_VERSION" | grep -Eq '^0\.[0-9]+\.[0-9]+(\.[0-9]+)?(~rc[0-9]+)?$' || { echo "the version $PKG_VERSION is not 0.M.N, 0.M.P.N or 0.M.P~rcN" >&2; exit 1; }
# A number tag v0.1.N must name the commit count of the tagged commit, so that the COPR rpm and
# the release page have the same version.
for tag in $(git tag --points-at HEAD | grep -E '^v0\.1\.[0-9]+$' || true); do
    [ "${tag#v}" = "$PKG_VERSION" ] || { echo "the tag $tag is not v$PKG_VERSION, the commit count of this commit" >&2; exit 1; }
done
# A release tag v0.M.P or v0.M.P-rcN on this commit must be the tag the version came from.
for tag in $(git tag --points-at HEAD | grep -E '^v0\.([2-9]|[1-9][0-9]+)\.(0|[1-9][0-9]*)(-rc[1-9][0-9]*)?$' || true); do
    case $PKG_VERSION in
        *"~"*) want=v$(printf '%s' "$PKG_VERSION" | sed 's/~/-/') ;;
        *) want=v$PKG_VERSION ;;
    esac
    # a candidate and its final may both point here: the final wins in version.sh, so a candidate is then fine
    [ "$tag" = "$want" ] || case $tag in *-rc*) [ "$PKG_VERSION" = "${tag#v}" ] || [ "${tag%-rc*}" = "v$PKG_VERSION" ] || { echo "the tag $tag is not v$PKG_VERSION" >&2; exit 1; } ;; *) echo "the tag $tag is not v$PKG_VERSION" >&2; exit 1 ;; esac
done
version=$PKG_VERSION
commit=$PKG_COMMIT
top=$(mktemp -d)
mkdir -p "$top/SOURCES" "$top/SPECS" "$outdir"
git archive --format=tar.gz --prefix="chiltuipa-$commit/" -o "$top/SOURCES/chiltuipa-$commit.tar.gz" HEAD
# Leave dj_models off in COPR until a published model release asset exists, so COPR builds
# do not depend on extra download servers or ship a package without the separator.
{ printf '%%global pkg_version %s\n%%global pkg_release %s\n%%global commit %s\n' "$version" "$RELEASE" "$commit"; cat "$spec"; } > "$top/SPECS/chiltuipa.spec"
rpmbuild -bs --define "_topdir $top" --define "_srcrpmdir $outdir" "$top/SPECS/chiltuipa.spec"
rm -rf "$top"
