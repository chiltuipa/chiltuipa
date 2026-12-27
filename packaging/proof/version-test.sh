#!/bin/sh
# Test of packaging/version.sh in a throwaway repository: the count, the refusal of a shallow clone,
# the override from the environment, and the agreement of the file names.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
dir=$(mktemp -d); trap 'rm -rf "$dir"' EXIT
fail=0
check() { # name want got
    if [ "$2" = "$3" ]; then echo "ok:   $1"; else echo "FAIL: $1: wanted '$2', got '$3'"; fail=1; fi
}
git init -q "$dir/r"; cd "$dir/r"
git config user.name t; git config user.email t@example.invalid
for i in 1 2 3; do echo "$i" > f; git add f; git commit -q -m "c$i"; done
unset PKG_VERSION PKG_COMMIT RELEASE RPM_FILE DEB_FILE TAR_FILE FLATPAK_FILE
export PKG_ARCH=x86_64  # the names do not depend on the machine the test runs on
check "three commits are 0.1.3" 0.1.3 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
check "rpm name" chiltuipa-0.1.3-1.x86_64.rpm "$(. "$here/version.sh" && echo "$RPM_FILE")"
check "deb name" chiltuipa_0.1.3-1_amd64.deb "$(. "$here/version.sh" && echo "$DEB_FILE")"
check "archive name" chiltuipa-0.1.3-x86_64-linux.tar.gz "$(. "$here/version.sh" && echo "$TAR_FILE")"
check "flatpak name" io.github.chiltuipa.Chiltuipa-0.1.3.x86_64.flatpak "$(. "$here/version.sh" && echo "$FLATPAK_FILE")"
check "names for ARM" "chiltuipa-0.1.3-1.aarch64.rpm chiltuipa_0.1.3-1_arm64.deb chiltuipa-0.1.3-aarch64-linux.tar.gz" "$(PKG_ARCH=aarch64; . "$here/version.sh" && echo "$RPM_FILE $DEB_FILE $TAR_FILE")"
check "commit has 8 characters" 8 "$(. "$here/version.sh" && printf %s "$PKG_COMMIT" | wc -c | tr -d ' ')"
echo 4 > f; git commit -q -am c4
check "four commits are 0.1.4" 0.1.4 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
# the environment wins, as inside the build containers (no git there)
check "environment override" 0.1.99 "$(PKG_VERSION=0.1.99 PKG_COMMIT=abcd1234 sh -c '. "$1/version.sh"; echo "$PKG_VERSION"' x "$here")"
# a shallow clone is refused
git clone -q --depth 1 "file://$dir/r" "$dir/shallow"
if (cd "$dir/shallow" && sh -c '. "$1/version.sh"' x "$here") >/dev/null 2>&1; then
    echo "FAIL: a shallow clone was accepted"; fail=1
else
    echo "ok:   a shallow clone is refused"
fi
# srpm.sh refuses a release tag that is not the commit count (it stops before rpmbuild)
mkdir -p "$dir/r/packaging" "$dir/r/.copr"
cp "$here/version.sh" "$dir/r/packaging/"; cp "$here/../.copr/srpm.sh" "$dir/r/.copr/"
git add -A; git commit -q -m c5
git tag v0.1.99
out=$(sh .copr/srpm.sh "$dir/o" /nonexistent.spec 2>&1 || true)
case $out in *"is not v0.1.5"*) echo "ok:   srpm.sh refuses the tag v0.1.99 on commit 5";; *) echo "FAIL: srpm.sh accepted a wrong tag: $out"; fail=1;; esac
git tag -d v0.1.99 >/dev/null; git tag v0.1.5
out=$(sh .copr/srpm.sh "$dir/o" /nonexistent.spec 2>&1 || true)
case $out in *"is not v0.1"*) echo "FAIL: srpm.sh refused the right tag: $out"; fail=1;; *) echo "ok:   srpm.sh takes the tag v0.1.5 on commit 5";; esac
# release tags: candidate, final, and builds of main after the final tag
git tag -d v0.1.5 >/dev/null
git tag v0.2.0-rc1
check "tag v0.2.0-rc1 is 0.2.0~rc1" '0.2.0~rc1' "$(. "$here/version.sh" && echo "$PKG_VERSION")"
check "rc rpm name" 'chiltuipa-0.2.0-rc1-1.x86_64.rpm' "$(. "$here/version.sh" && echo "$RPM_FILE")"
out=$(sh .copr/srpm.sh "$dir/o" /nonexistent.spec 2>&1 || true)
case $out in *"is not 0.M.N"*) echo "FAIL: srpm.sh refused an rc version: $out"; fail=1;; *) echo "ok:   srpm.sh takes the version 0.2.0~rc1";; esac
echo 6 > f; git commit -q -am c6
check "a build after the candidate is still 0.1.N" 0.1.6 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag v0.2.0
check "tag v0.2.0 is 0.2.0" 0.2.0 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
echo 7 > f; git commit -q -am c7
check "first build after v0.2.0 is 0.2.0.1" 0.2.0.1 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
echo 8 > f; git commit -q -am c8
check "second build after v0.2.0 is 0.2.0.2" 0.2.0.2 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
# tags that are not release tags, and a candidate after its final
git tag -d v0.2.0-rc1 v0.2.0 >/dev/null
for t in v0.0.0 v0.1.0 v0.1.0-rc1 v0.02.0 v0.2.0-rc0; do
    git tag "$t"; check "tag $t is not a release tag" 0.1.8 "$(. "$here/version.sh" && echo "$PKG_VERSION")"; git tag -d "$t" >/dev/null
done
git tag v0.2.0-rc2; git tag v0.2.0-rc10
check "rc10 is above rc2" '0.2.0~rc10' "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag v0.2.0
check "final and candidates on one commit: the final wins" 0.2.0 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag -d v0.2.0-rc2 v0.2.0-rc10 >/dev/null
echo 9 > f; git commit -q -am c9
git tag v0.2.0-rc4
if (. "$here/version.sh") >/dev/null 2>&1; then echo "FAIL: a candidate after its final was accepted"; fail=1; else echo "ok:   a candidate after its final is refused"; fi
git tag -d v0.2.0-rc4 >/dev/null
check "main after the final is 0.2.0.N again" 0.2.0.1 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
# repair releases: v0.M.P and its candidates, above the earlier release and below the next minor
git tag v0.2.1-rc1
check "tag v0.2.1-rc1 after v0.2.0 is 0.2.1~rc1" '0.2.1~rc1' "$(. "$here/version.sh" && echo "$PKG_VERSION")"
check "rc name of a repair release" 'chiltuipa-0.2.1-rc1-1.x86_64.rpm' "$(. "$here/version.sh" && echo "$RPM_FILE")"
out=$(sh .copr/srpm.sh "$dir/o" /nonexistent.spec 2>&1 || true)
case $out in *"is not 0.M.N"*|*"is not v0.2"*) echo "FAIL: srpm.sh refused 0.2.1~rc1: $out"; fail=1;; *) echo "ok:   srpm.sh takes the version 0.2.1~rc1";; esac
git tag v0.2.1
check "tag v0.2.1 is 0.2.1" 0.2.1 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
out=$(sh .copr/srpm.sh "$dir/o" /nonexistent.spec 2>&1 || true)
case $out in *"is not v0.2"*|*"is not 0.M.N"*) echo "FAIL: srpm.sh refused the tag v0.2.1: $out"; fail=1;; *) echo "ok:   srpm.sh takes the tag v0.2.1";; esac
git tag -d v0.2.1-rc1 >/dev/null
echo 10 > f; git commit -q -am c10
check "first build after v0.2.1 is 0.2.1.1" 0.2.1.1 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag v0.2.1-rc2
if (. "$here/version.sh") >/dev/null 2>&1; then echo "FAIL: a candidate after its final v0.2.1 was accepted"; fail=1; else echo "ok:   a candidate after its final v0.2.1 is refused"; fi
git tag -d v0.2.1-rc2 >/dev/null
git tag v0.2.2-rc1
check "a candidate of the next repair release is accepted" '0.2.2~rc1' "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag -d v0.2.2-rc1 >/dev/null
git tag v0.3.0-rc1
check "a candidate of the next minor is 0.3.0~rc1" '0.3.0~rc1' "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag -d v0.3.0-rc1 >/dev/null
git tag v0.3.0
check "tag v0.3.0 is 0.3.0" 0.3.0 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
echo 11 > f; git commit -q -am c11
check "first build after v0.3.0 is 0.3.0.1" 0.3.0.1 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag -d v0.3.0 >/dev/null
for t in v0.2.01 v0.2.1.1 v0.2.-1; do
    git tag "$t"; check "tag $t is not a release tag" 0.2.1.2 "$(. "$here/version.sh" && echo "$PKG_VERSION")"; git tag -d "$t" >/dev/null
done
# a release tagged on another branch (main), not in the history of this one (pre-launch): the build is 0.M.P.N of that tag
git branch -q side; git checkout -q side
echo s > f; git commit -q -am side1; git tag v0.3.0; git checkout -q -
echo 12 > f; git commit -q -am c12; echo 13 > f; git commit -q -am c13
check "a build after a tag that is not in its history is 0.3.0.2" 0.3.0.2 "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag v0.4.0-rc1
check "the candidate of the next minor is above those builds" '0.4.0~rc1' "$(. "$here/version.sh" && echo "$PKG_VERSION")"
git tag -d v0.4.0-rc1 v0.3.0 >/dev/null
if [ "$fail" = 0 ]; then echo "version.sh: all tests passed"; else echo "version.sh: tests failed"; exit 1; fi
