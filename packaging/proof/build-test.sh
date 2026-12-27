#!/bin/bash
# Test of packaging/build.sh: a step whose FIRST command fails is a failed step (the run is red and names it), the steps
# that need it are skipped and named, and SHA256SUMS is written for the files that exist.
#   CHILPA_CLONE=/path/to/a/chilpa/checkout packaging/proof/build-test.sh
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
mkdir -p "$t/bin" "$t/w/out"; cp -r "${CHILPA_CLONE:?path of a Chilpa checkout}/." "$t/w/chilpa/"
# a podman that fails the image build (the first command of every step) and does nothing else
printf '#!/bin/sh\ncase "$1" in image) exit 1;; build) exit 1;; esac\nexit 0\n' > "$t/bin/podman"; chmod +x "$t/bin/podman"
echo x > "$t/w/out/chiltuipa-9.9.9-1.x86_64.rpm"
out=$(PATH="$t/bin:$PATH" WORK="$t/w" bash "$here/build.sh" rpm deb 2>&1); rc=$?
fail=0; ok() { echo "PASS: $*"; }; bad() { echo "FAIL: $*"; fail=1; }
[ $rc != 0 ] && ok "the run ends with a non-zero status ($rc)" || bad "status 0"
echo "$out" | grep -q "STEP FAILED: rpm" && ok "rpm named as failed (its first command failed)" || bad "rpm not named"
echo "$out" | grep -q "STEP OK: rpm" && bad "rpm counted as OK" || ok "rpm not counted as OK"
echo "$out" | grep -q "STEP SKIPPED: deb (needs old" && ok "deb skipped and named" || bad "deb"
grep -q chiltuipa-9.9.9 "$t/w/out/SHA256SUMS" && ok "SHA256SUMS written for the file that exists" || bad "no SHA256SUMS"
[ $fail = 0 ] && echo "RESULT: PASS" || { echo "RESULT: FAIL"; echo "$out" | tail -15; }
exit $fail
