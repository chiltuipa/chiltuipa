#!/bin/sh
# The ONE place that makes the version of a build. Read ("." this file) by .copr/srpm.sh, build.sh
# and the proof scripts (the preview and release workflows will read it too).
#
# Before the first full release every build is 0.1.N, where N is the number of commits of the history of
# the commit that is built (git rev-list --count HEAD): it rises with every change on main, and the
# same commit has the same version everywhere (the COPR rpm, the release page, the preview).
#
# Release tags change the base:
#   tag v0.M.P-rcN on the commit   0.M.P~rcN  (the tilde sorts below 0.M.P and above every earlier release, in rpm and dpkg)
#   tag v0.M.P on the commit       0.M.P      (P is 0 for the first release of a minor, a repair release is v0.M.1, v0.M.2, ...)
#   later builds of main           0.M.P.N, N the number of commits since the newest final tag v0.M.P (0.2.0.1, 0.2.0.2, ...);
#                                  above 0.M.P and below the next release 0.M.(P+1)~rc1 and 0.(M+1).0~rc1
# The tag must be an ancestor of main (squash-merged release branches never are). Tags with M below 2, a candidate
# after its final (same or later version merged), are not release tags: the first is ignored, the second refused.
# The same rule holds for every later tag: the newest final tag v0.M.P reachable from the commit is the base.
# No date and no commit are in the version; the commit is shown by "chiltuipa --version" and kept in
# the package text. The rpm and the deb are VERSION-1.
#
# Run from the repository with its whole history and its tags. Inside the build containers (no git
# there) the values come from the environment (PKG_VERSION, PKG_COMMIT), which build.sh sets.
if [ -z "${PKG_VERSION:-}" ]; then
  if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
    echo "version.sh: the clone is shallow, the commit count would be wrong" >&2
    return 1 2>/dev/null || exit 1
  fi
  # Release tags are v0.M.P and v0.M.P-rcN with M of 2 or more (0.1.N is the number scheme before 0.2.0,
  # so v0.1.0 must never count as a release).
  _m='([2-9]|[1-9][0-9]+)'
  _p='(0|[1-9][0-9]*)'
  _rc=$(git tag --points-at HEAD | grep -E "^v0\\.$_m\\.$_p-rc[1-9][0-9]*\$" | sort -V | tail -n 1 || true)
  _final=$(git tag --points-at HEAD | grep -E "^v0\\.$_m\\.$_p\$" | sort -V | tail -n 1 || true)
  _merged=$(git tag --merged HEAD | grep -E "^v0\\.$_m\\.$_p\$" | sort -V | tail -n 1 || true)
  # A release is tagged on main, and a commit of pre-launch need not have that tag in its history. So the newest final tag
  # made at or before this commit is the base of the 0.M.P.N builds too (the count starts at the common ancestor of the
  # tag and the commit), and a build after 0.3.0 is 0.3.0.N, below 0.4.0~rc1.
  _base=$_merged; _headct=$(git log -1 --format=%ct HEAD)
  for _t in $(git tag | grep -E "^v0\\.$_m\\.$_p\$" | sort -V); do
    [ "$(git log -1 --format=%ct "$_t")" -le "$_headct" ] && _base=$_t
  done
  if [ -n "$_final" ]; then
    PKG_VERSION=${_final#v}
  elif [ -n "$_rc" ]; then
    # A candidate made after a final tag of the same or a later version is below a published version: refuse.
    _rcbase=${_rc#v}; _rcbase=${_rcbase%-rc*}
    _mergedbase=${_merged#v}
    if [ -n "$_merged" ] && [ "$(printf '%s\n%s\n' "$_rcbase" "$_mergedbase" | sort -V | tail -n 1)" = "$_mergedbase" ]; then
      echo "version.sh: the tag $_rc is on a commit that already contains $_merged: a candidate after its final is below a published version" >&2
      return 1 2>/dev/null || exit 1
    fi
    PKG_VERSION=${_rc#v}
    PKG_VERSION=${PKG_VERSION%-rc*}~rc${_rc##*-rc}
  elif [ -n "$_base" ]; then
    PKG_VERSION=${_base#v}.$(git rev-list --count "$(git merge-base "$_base" HEAD 2>/dev/null || echo "$_base")..HEAD")
  else
    PKG_VERSION=0.1.$(git rev-list --count HEAD)
  fi
  unset _m _p _rc _final _merged _rcbase _mergedbase _base _headct _t
  PKG_COMMIT=$(git rev-parse --short=8 HEAD)
fi
# File names: GitHub may rewrite a tilde in an asset name, so the files say -rcN, the package version keeps the tilde.
FILE_VERSION=$(printf '%s' "$PKG_VERSION" | sed 's/~/-/')
RELEASE=${RELEASE:-1}
RPM_VERSION=$PKG_VERSION
DEB_VERSION="$PKG_VERSION-$RELEASE"
# The machine the files are for, as rpm names it (PKG_ARCH, else this one); the deb has its own name for it.
PKG_ARCH=${PKG_ARCH:-$(uname -m)}
case $PKG_ARCH in x86_64) DEB_ARCH=amd64;; aarch64) DEB_ARCH=arm64;; *) DEB_ARCH=$PKG_ARCH;; esac
RPM_FILE=${RPM_FILE:-chiltuipa-$FILE_VERSION-$RELEASE.$PKG_ARCH.rpm}
DEB_FILE=${DEB_FILE:-chiltuipa_${FILE_VERSION}-${RELEASE}_$DEB_ARCH.deb}
TAR_FILE=${TAR_FILE:-chiltuipa-$FILE_VERSION-$PKG_ARCH-linux.tar.gz}
RPM_GENERIC_FILE=${RPM_GENERIC_FILE:-chiltuipa-$FILE_VERSION-$RELEASE.generic.$PKG_ARCH.rpm}
RPM_RHEL9_FILE=${RPM_RHEL9_FILE:-chiltuipa-$FILE_VERSION-$RELEASE.rhel9.$PKG_ARCH.rpm}
DEB_UBUNTU2204_FILE=${DEB_UBUNTU2204_FILE:-chiltuipa_${FILE_VERSION}-${RELEASE}_ubuntu22.04_$DEB_ARCH.deb}
ARCH_FILE=${ARCH_FILE:-chiltuipa-bin-$PKG_VERSION-$RELEASE-$PKG_ARCH.pkg.tar.zst}
APPIMAGE_FILE=${APPIMAGE_FILE:-chiltuipa-$FILE_VERSION-$PKG_ARCH.AppImage}
FLATPAK_FILE=${FLATPAK_FILE:-io.github.chiltuipa.Chiltuipa-$FILE_VERSION.$PKG_ARCH.flatpak}
export RPM_GENERIC_FILE RPM_RHEL9_FILE DEB_UBUNTU2204_FILE ARCH_FILE APPIMAGE_FILE PKG_VERSION PKG_COMMIT PKG_ARCH DEB_ARCH RELEASE RPM_FILE DEB_FILE TAR_FILE FLATPAK_FILE
