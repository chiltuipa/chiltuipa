#!/bin/bash
# Tests for packaging/macos/build-pkg.sh and packaging/macos/check-download.sh.
# Runs on Linux without macOS hardware using --dry-run and invalid-input cases.
#   tools/tests/macos-pkg/test.sh
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
build_pkg="$repo/packaging/macos/build-pkg.sh"
check_dl="$repo/packaging/macos/check-download.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }

assert_eq() {
    local got=$1 want=$2 msg=$3
    if [ "$got" = "$want" ]; then ok "$msg"; else bad "$msg (got '$got', want '$want')"; fi
}
assert_contains() {
    local haystack=$1 needle=$2 msg=$3
    if printf '%s\n' "$haystack" | grep -qF -- "$needle"; then ok "$msg"; else bad "$msg (missing '$needle')"; fi
}
assert_not_contains() {
    local haystack=$1 needle=$2 msg=$3
    if printf '%s\n' "$haystack" | grep -qF -- "$needle"; then bad "$msg (unexpected '$needle')"; else ok "$msg"; fi
}
assert_fails() {
    local msg=$1
    shift
    if "$@" >/dev/null 2>&1; then bad "$msg (unexpectedly succeeded)"; else ok "$msg"; fi
}

# Prepare a staged folder fixture.
stage="$tmp/stage"
mkdir -p "$stage/licenses"
printf '#!/bin/sh\necho chiltuipa 0.5.0\n' > "$stage/chiltuipa"
chmod 755 "$stage/chiltuipa"
printf 'MIT License\n' > "$stage/LICENSE"
printf 'Start guide\n' > "$stage/START.txt"
printf 'Third party licenses\n' > "$stage/licenses/THIRD-PARTY-LICENSES.txt"

# 1. build-pkg.sh dry-run without signing
out=$("$build_pkg" --src "$stage" --version 0.5.0 --out "$tmp/chiltuipa.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg dry-run unsigned: status 0"
assert_contains "$out" "./bin/chiltuipa" "build-pkg stages bin/chiltuipa"
assert_contains "$out" "./share/doc/chiltuipa/LICENSE" "build-pkg stages LICENSE"
assert_contains "$out" "./share/doc/chiltuipa/START.txt" "build-pkg stages START.txt"
assert_contains "$out" "./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt" "build-pkg stages licenses/"
assert_contains "$out" "--install-location /usr/local" "build-pkg installs under /usr/local"
assert_contains "$out" "productbuild --package" "build-pkg invokes productbuild"
assert_not_contains "$out" "--sign" "build-pkg unsigned omits --sign"

# 2. build-pkg.sh dry-run with signing and custom identifier
out=$("$build_pkg" --src "$stage" --version 0.5.1~rc1 --identifier io.github.chiltuipa.test --sign "Developer ID Installer: Test" --out "$tmp/signed.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg dry-run signed: status 0"
assert_contains "$out" "--identifier io.github.chiltuipa.test" "build-pkg uses custom identifier"
assert_contains "$out" "--sign Developer ID Installer: Test --timestamp" "build-pkg signs with timestamp"

# 3. build-pkg.sh rejects bad inputs
mkdir -p "$tmp/empty"
assert_fails "build-pkg rejects bad version" "$build_pkg" --src "$stage" --version "0.5.0;rm" --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg rejects bad identifier" "$build_pkg" --src "$stage" --version 0.5.0 --identifier "bad/id" --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg rejects missing binary" "$build_pkg" --src "$tmp/empty" --version 0.5.0 --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg rejects unknown option" "$build_pkg" --src "$stage" --version 0.5.0 --unknown

# 4. build-pkg.sh accepts binary-only stage (no optional docs)
mkdir -p "$tmp/minstage"
cp "$stage/chiltuipa" "$tmp/minstage/chiltuipa"
out=$("$build_pkg" --src "$tmp/minstage" --version 0.5.0 --out "$tmp/min.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg binary-only stage: status 0"
assert_not_contains "$out" "share/doc" "build-pkg binary-only stage omits share/doc"

# 5. check-download.sh dry-run for pkg, tarball, binary
touch "$tmp/test.pkg" "$tmp/test.tar.gz"
out=$("$check_dl" --pkg "$tmp/test.pkg" --simulate-quarantine --dry-run 2>&1)
assert_eq "$?" 0 "check-download --pkg dry-run: status 0"
assert_contains "$out" "com.apple.quarantine" "check-download --pkg simulates quarantine"
assert_contains "$out" "pkgutil --check-signature" "check-download --pkg checks signature"
assert_contains "$out" "xcrun stapler validate" "check-download --pkg validates staple"
assert_contains "$out" "spctl --assess --type install" "check-download --pkg runs spctl"

out=$("$check_dl" --tarball "$tmp/test.tar.gz" --dry-run 2>&1)
assert_eq "$?" 0 "check-download --tarball dry-run: status 0"
assert_contains "$out" "codesign --verify --strict --check-notarization" "check-download --tarball checks notarisation"

out=$("$check_dl" --binary "$stage/chiltuipa" --simulate-quarantine --dry-run 2>&1)
assert_eq "$?" 0 "check-download --binary dry-run: status 0"
assert_contains "$out" "spctl --assess --type install" "check-download --binary runs spctl"

# 6. check-download.sh rejects bad inputs
assert_fails "check-download rejects missing file" "$check_dl" --pkg "$tmp/missing.pkg" --dry-run
assert_fails "check-download rejects two modes" "$check_dl" --pkg "$tmp/test.pkg" --binary "$stage/chiltuipa" --dry-run
assert_fails "check-download rejects no mode" "$check_dl" --dry-run
assert_fails "check-download rejects unknown option" "$check_dl" --unknown

echo
if [ "$fail" = 0 ]; then
    echo "RESULT: PASS"
else
    echo "RESULT: FAIL"
fi
exit "$fail"
