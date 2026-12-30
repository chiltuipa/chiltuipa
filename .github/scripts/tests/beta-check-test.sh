#!/bin/bash
# Offline unit tests for .github/scripts/beta-check.sh using a stub `gh` binary.
set -euo pipefail

script_dir=$(cd "$(dirname "$0")/.." && pwd)
check="$script_dir/beta-check.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

sha_new="1111111111111111111111111111111111111111"
sha_old="2222222222222222222222222222222222222222"
tag_obj="3333333333333333333333333333333333333333"

make_stub() {
    local stub="$1" beta_type="$2" beta_sha="$3" beta_rc="$4" ci_count="$5" deref_sha="${6:-}"
    cat > "$stub" <<EOF
#!/bin/bash
if [[ "\$1" == "api" && "\$2" == *"/git/ref/tags/beta" ]]; then
    if [ "$beta_rc" -ne 0 ]; then exit "$beta_rc"; fi
    printf '%s %s\n' "$beta_type" "$beta_sha"
    exit 0
fi
if [[ "\$1" == "api" && "\$2" == *"/git/tags/"* ]]; then
    printf '%s\n' "$deref_sha"
    exit 0
fi
if [[ "\$1" == "api" && "\$2" == *"/actions/workflows/ci.yml/runs"* ]]; then
    printf '%s\n' "$ci_count"
    exit 0
fi
echo "unexpected stub call: \$*" >&2
exit 99
EOF
    chmod +x "$stub"
}

pass=0
fail=0

assert_eq() {
    local name="$1" got="$2" want="$3"
    if [ "$got" = "$want" ]; then
        echo "ok: $name"
        pass=$((pass + 1))
    else
        echo "FAIL: $name (got '$got', want '$want')" >&2
        fail=$((fail + 1))
    fi
}

# 1. New green commit when beta points to an older commit -> publish=true
make_stub "$tmp/gh1" "commit" "$sha_old" 0 1
: > "$tmp/out1"
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="$sha_new" FORCE=false GITHUB_OUTPUT="$tmp/out1" GH_API_BIN="$tmp/gh1" "$check" >/dev/null || rc=$?
assert_eq "new green commit exit" "$rc" "0"
assert_eq "new green commit publish" "$(grep '^publish=' "$tmp/out1")" "publish=true"

# 2. Unchanged commit (lightweight tag) -> publish=false, exit 0
make_stub "$tmp/gh2" "commit" "$sha_new" 0 1
: > "$tmp/out2"
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="$sha_new" FORCE=false GITHUB_OUTPUT="$tmp/out2" GH_API_BIN="$tmp/gh2" "$check" >/dev/null || rc=$?
assert_eq "unchanged commit exit" "$rc" "0"
assert_eq "unchanged commit publish" "$(grep '^publish=' "$tmp/out2")" "publish=false"

# 3. Unchanged commit (annotated tag dereferenced) -> publish=false, exit 0
make_stub "$tmp/gh3" "tag" "$tag_obj" 0 1 "$sha_new"
: > "$tmp/out3"
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="$sha_new" FORCE=false GITHUB_OUTPUT="$tmp/out3" GH_API_BIN="$tmp/gh3" "$check" >/dev/null || rc=$?
assert_eq "annotated unchanged exit" "$rc" "0"
assert_eq "annotated unchanged publish" "$(grep '^publish=' "$tmp/out3")" "publish=false"

# 4. Unchanged commit with FORCE=true -> publish=true
make_stub "$tmp/gh4" "commit" "$sha_new" 0 1
: > "$tmp/out4"
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="$sha_new" FORCE=true GITHUB_OUTPUT="$tmp/out4" GH_API_BIN="$tmp/gh4" "$check" >/dev/null || rc=$?
assert_eq "force unchanged exit" "$rc" "0"
assert_eq "force unchanged publish" "$(grep '^publish=' "$tmp/out4")" "publish=true"

# 5. No existing beta tag yet + green ci -> publish=true
make_stub "$tmp/gh5" "" "" 1 2
: > "$tmp/out5"
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="$sha_new" FORCE=false GITHUB_OUTPUT="$tmp/out5" GH_API_BIN="$tmp/gh5" "$check" >/dev/null || rc=$?
assert_eq "first beta exit" "$rc" "0"
assert_eq "first beta publish" "$(grep '^publish=' "$tmp/out5")" "publish=true"

# 6. Changed commit with red/missing ci -> exit 1, publish=false
make_stub "$tmp/gh6" "commit" "$sha_old" 0 0
: > "$tmp/out6"
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="$sha_new" FORCE=false GITHUB_OUTPUT="$tmp/out6" GH_API_BIN="$tmp/gh6" "$check" >/dev/null 2>&1 || rc=$?
assert_eq "red ci exit" "$rc" "1"
assert_eq "red ci publish" "$(grep '^publish=' "$tmp/out6")" "publish=false"

# 7. Invalid SHA -> exit 1
make_stub "$tmp/gh7" "commit" "$sha_old" 0 1
rc=0
GITHUB_REPOSITORY=chiltuipa/chiltuipa HEAD_SHA="not-a-sha" FORCE=false GH_API_BIN="$tmp/gh7" "$check" >/dev/null 2>&1 || rc=$?
assert_eq "invalid sha exit" "$rc" "1"

echo "beta-check-test: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
