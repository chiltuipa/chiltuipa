#!/bin/bash
# Tests for packaging/macos/build-pkg.sh, check-download.sh, and check-bom.sh.
# Runs on Linux without macOS hardware using --dry-run, umask 077, and stubbed macOS tools.
#   tools/tests/macos-pkg/test.sh
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
build_pkg="$repo/packaging/macos/build-pkg.sh"
check_dl="$repo/packaging/macos/check-download.sh"
check_bom="$repo/packaging/macos/check-bom.sh"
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
assert_line() {
    local haystack=$1 needle=$2 msg=$3
    if printf '%s\n' "$haystack" | grep -qxF -- "$needle"; then ok "$msg"; else bad "$msg (missing line '$needle')"; fi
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
mkdir -p "$stage/licenses/sub"
printf '#!/bin/sh\necho chiltuipa 0.5.0\n' > "$stage/chiltuipa"
chmod 755 "$stage/chiltuipa"
printf 'MIT License\n' > "$stage/LICENSE"
printf 'Unsigned test build\n' > "$stage/START.txt"
printf 'Third party licenses\n' > "$stage/licenses/THIRD-PARTY-LICENSES.txt"
printf 'Sub license\n' > "$stage/licenses/sub/OTHER.txt"
chmod 600 "$stage/licenses/THIRD-PARTY-LICENSES.txt" "$stage/licenses/sub/OTHER.txt"
chmod 700 "$stage/licenses/sub"

# 1. build-pkg.sh dry-run without signing (under umask 077 to verify explicit modes)
out=$(umask 077 && "$build_pkg" --src "$stage" --version 0.5.0 --out "$tmp/chiltuipa.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg dry-run unsigned under umask 077: status 0"
assert_line "$out" "755 ./bin" "build-pkg sets 755 on bin/ under umask 077"
assert_line "$out" "755 ./bin/chiltuipa" "build-pkg sets 755 on bin/chiltuipa"
assert_line "$out" "755 ./share" "build-pkg sets 755 on share/ under umask 077"
assert_line "$out" "755 ./share/doc" "build-pkg sets 755 on share/doc/ under umask 077"
assert_line "$out" "755 ./share/doc/chiltuipa" "build-pkg sets 755 on share/doc/chiltuipa"
assert_line "$out" "644 ./share/doc/chiltuipa/LICENSE" "build-pkg sets 644 on LICENSE"
assert_not_contains "$out" "START.txt" "build-pkg does not stage unsigned tarball START.txt"
assert_line "$out" "755 ./share/doc/chiltuipa/licenses/sub" "build-pkg sets 755 on licenses/ subdir"
assert_line "$out" "644 ./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt" "build-pkg sets 644 on THIRD-PARTY-LICENSES.txt"
assert_line "$out" "644 ./share/doc/chiltuipa/licenses/sub/OTHER.txt" "build-pkg sets 644 on nested license file"
assert_contains "$out" "--install-location /usr/local" "build-pkg installs under /usr/local"
assert_contains "$out" "productbuild --package" "build-pkg invokes productbuild"
assert_not_contains "$out" "--sign" "build-pkg unsigned omits --sign"

# 2. build-pkg.sh dry-run with signing and custom identifier
out=$("$build_pkg" --src "$stage" --version 0.5.1~rc1 --identifier io.github.chiltuipa.test --sign "Developer ID Installer: Test" --out "$tmp/signed.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg dry-run signed: status 0"
assert_contains "$out" "--identifier io.github.chiltuipa.test" "build-pkg uses custom identifier"
assert_contains "$out" "--sign Developer ID Installer: Test --timestamp" "build-pkg signs with timestamp"

# 3. build-pkg.sh rejects bad inputs and missing/empty THIRD-PARTY-LICENSES.txt when signing
mkdir -p "$tmp/empty" "$tmp/nolicense" "$tmp/emptylicense/licenses"
cp "$stage/chiltuipa" "$tmp/nolicense/chiltuipa"
cp "$stage/chiltuipa" "$tmp/emptylicense/chiltuipa"
: > "$tmp/emptylicense/licenses/THIRD-PARTY-LICENSES.txt"
assert_fails "build-pkg rejects bad version" "$build_pkg" --src "$stage" --version "0.5.0;rm" --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg rejects bad identifier" "$build_pkg" --src "$stage" --version 0.5.0 --identifier "bad/id" --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg rejects missing binary" "$build_pkg" --src "$tmp/empty" --version 0.5.0 --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg rejects unknown option" "$build_pkg" --src "$stage" --version 0.5.0 --unknown
assert_fails "build-pkg --sign rejects missing THIRD-PARTY-LICENSES.txt" "$build_pkg" --src "$tmp/nolicense" --version 0.5.0 --sign "Developer ID Installer: Test" --out "$tmp/bad.pkg" --dry-run
assert_fails "build-pkg --sign rejects empty THIRD-PARTY-LICENSES.txt" "$build_pkg" --src "$tmp/emptylicense" --version 0.5.0 --sign "Developer ID Installer: Test" --out "$tmp/bad.pkg" --dry-run

# 4. build-pkg.sh accepts unsigned binary-only stage (no optional docs)
out=$("$build_pkg" --src "$tmp/nolicense" --version 0.5.0 --out "$tmp/min.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg unsigned binary-only stage: status 0"
assert_not_contains "$out" "share/doc" "build-pkg binary-only stage omits share/doc"

# 4b. build-pkg.sh stages models/ under /usr/local/share/chiltuipa/models with 755 dir and 644 files
mkdir -p "$stage/models"
printf 'model-fixture\n' > "$stage/models/small0.ckpt"
chmod 600 "$stage/models/small0.ckpt"
chmod 700 "$stage/models"
out=$(umask 077 && "$build_pkg" --src "$stage" --version 0.5.0 --out "$tmp/models.pkg" --dry-run 2>&1)
assert_eq "$?" 0 "build-pkg dry-run with models under umask 077: status 0"
assert_line "$out" "755 ./share/chiltuipa/models" "build-pkg sets 755 on share/chiltuipa/models"
assert_line "$out" "644 ./share/chiltuipa/models/small0.ckpt" "build-pkg sets 644 on model file"
rm -rf "$stage/models"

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
assert_contains "$out" "xattr -p com.apple.quarantine" "check-download --tarball dry-run reads archive quarantine"
assert_contains "$out" "codesign --verify --strict --check-notarization" "check-download --tarball checks notarisation"

out=$("$check_dl" --binary "$stage/chiltuipa" --simulate-quarantine --dry-run 2>&1)
assert_eq "$?" 0 "check-download --binary dry-run: status 0"
assert_contains "$out" "spctl --assess --type install" "check-download --binary runs spctl"

# 6. check-download.sh rejects bad inputs
assert_fails "check-download rejects missing file" "$check_dl" --pkg "$tmp/missing.pkg" --dry-run
assert_fails "check-download rejects two modes" "$check_dl" --pkg "$tmp/test.pkg" --binary "$stage/chiltuipa" --dry-run
assert_fails "check-download rejects no mode" "$check_dl" --dry-run
assert_fails "check-download rejects unknown option" "$check_dl" --unknown

# 7. check-download.sh --tarball with stubbed macOS tools verifies quarantine carryover
stubbin="$tmp/stubs"
log="$tmp/stub.log"
mkdir -p "$stubbin" "$tmp/pkgsrc/chiltuipa"
cp "$stage/chiltuipa" "$tmp/pkgsrc/chiltuipa/chiltuipa"
tar -czf "$tmp/real.tar.gz" -C "$tmp/pkgsrc" chiltuipa

cat > "$stubbin/xattr" <<'EOF'
#!/bin/sh
printf 'xattr %s\n' "$*" >> "$STUB_LOG"
if [ "$1" = "-p" ] && [ "$2" = "com.apple.quarantine" ]; then
    if [ -n "${STUB_QUARANTINE:-}" ]; then
        printf '%s\n' "$STUB_QUARANTINE"
        exit 0
    fi
    exit 1
fi
exit 0
EOF
cat > "$stubbin/codesign" <<'EOF'
#!/bin/sh
printf 'codesign %s\n' "$*" >> "$STUB_LOG"
exit 0
EOF
cat > "$stubbin/spctl" <<'EOF'
#!/bin/sh
printf 'spctl %s\n' "$*" >> "$STUB_LOG"
exit 0
EOF
chmod 755 "$stubbin/xattr" "$stubbin/codesign" "$stubbin/spctl"

: > "$log"
out=$(PATH="$stubbin:$PATH" STUB_LOG="$log" STUB_QUARANTINE="" "$check_dl" --tarball "$tmp/real.tar.gz" 2>&1)
rc=$?
if [ "$rc" -ne 0 ]; then ok "check-download --tarball refuses unmarked archive"; else bad "check-download --tarball accepted unmarked archive"; fi
assert_not_contains "$out" "OK:" "check-download --tarball unmarked archive does not print OK"

: > "$log"
out=$(PATH="$stubbin:$PATH" STUB_LOG="$log" STUB_QUARANTINE="0081;12345678;Safari;" "$check_dl" --tarball "$tmp/real.tar.gz" 2>&1)
assert_eq "$?" 0 "check-download --tarball passes with archive quarantine"
assert_contains "$out" "OK: tarball binary passed" "check-download --tarball prints OK when quarantined"
stub_log=$(cat "$log")
assert_contains "$stub_log" "xattr -p com.apple.quarantine $tmp/real.tar.gz" "check-download reads quarantine from archive"
assert_contains "$stub_log" "xattr -w com.apple.quarantine 0081;12345678;Safari;" "check-download copies quarantine onto unpacked binary"
assert_contains "$stub_log" "spctl --assess --type install --verbose=4" "check-download runs spctl on quarantined unpacked binary"

# 8. check-bom.sh with stubbed lsbom verifies modes, non-empty output, and required entries
cat > "$stubbin/lsbom" <<'EOF'
#!/bin/sh
if [ "$1" = "-p" ] && [ "$2" = "mf" ]; then
    cat "$3"
    exit 0
fi
exit 2
EOF
chmod 755 "$stubbin/lsbom"

printf '40755\t.\n40755\t./bin\n100755\t./bin/chiltuipa\n40755\t./share\n40755\t./share/doc\n40755\t./share/doc/chiltuipa\n40755\t./share/doc/chiltuipa/licenses\n100644\t./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt\n' > "$tmp/good.bom"
printf '40755\t.\n40700\t./bin\n100755\t./bin/chiltuipa\n40755\t./share\n40755\t./share/doc\n40755\t./share/doc/chiltuipa\n40755\t./share/doc/chiltuipa/licenses\n100644\t./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt\n' > "$tmp/bad-dir.bom"
printf '40755\t.\n40755\t./bin\n100700\t./bin/chiltuipa\n40755\t./share\n40755\t./share/doc\n40755\t./share/doc/chiltuipa\n40755\t./share/doc/chiltuipa/licenses\n100644\t./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt\n' > "$tmp/bad-bin.bom"
: > "$tmp/empty.bom"

out=$(PATH="$stubbin:$PATH" "$check_bom" "$tmp/good.bom" 2>&1)
assert_eq "$?" 0 "check-bom accepts valid 0755 directories and binary"
assert_fails "check-bom rejects 0700 directory" env PATH="$stubbin:$PATH" "$check_bom" "$tmp/bad-dir.bom"
assert_fails "check-bom rejects 0700 binary" env PATH="$stubbin:$PATH" "$check_bom" "$tmp/bad-bin.bom"
assert_fails "check-bom rejects empty lsbom output" env PATH="$stubbin:$PATH" "$check_bom" "$tmp/empty.bom"

echo
if [ "$fail" = 0 ]; then
    echo "RESULT: PASS"
else
    echo "RESULT: FAIL"
fi
exit "$fail"
