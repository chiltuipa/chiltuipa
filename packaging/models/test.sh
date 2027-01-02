#!/bin/bash
# Offline tests for packaging/models/fetch-models.sh and packaging/models/build-asset.sh.
# Uses synthetic files only; never touches the network.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
fetch="$here/fetch-models.sh"
build_asset="$here/build-asset.sh"

tmp=$(mktemp -d)
trap 'chmod -R u+rwX "$tmp" 2>/dev/null || true; rm -rf "$tmp"' EXIT

pass=0
fail=0
ok()  { echo "PASS: $*"; pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }

assert_fails() {
    local msg=$1
    shift
    if "$@" >/dev/null 2>&1; then
        bad "$msg (unexpectedly succeeded)"
    else
        ok "$msg"
    fi
}

assert_succeeds() {
    local msg=$1
    shift
    if "$@" >/dev/null 2>&1; then
        ok "$msg"
    else
        bad "$msg (unexpectedly failed)"
    fi
}

sha_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

# Build tiny deterministic fixture models and a test manifest.
src="$tmp/src"
mkdir -p "$src"
printf 'alpha-model-bytes-0123456789' > "$src/alpha.bin"
printf 'beta-model-bytes-abcdefghij!' > "$src/beta.bin"
alpha_size=$(wc -c < "$src/alpha.bin" | tr -d '[:space:]')
beta_size=$(wc -c < "$src/beta.bin" | tr -d '[:space:]')
alpha_sha=$(sha_of "$src/alpha.bin")
beta_sha=$(sha_of "$src/beta.bin")

manifest="$tmp/models.toml"
cat > "$manifest" <<EOF
[asset]
name = "test-dj-models.tar.gz"
checksum_file = "test-dj-models.tar.gz.sha256"

[[model]]
id = "beats"
role = "beats"
file_name = "alpha.bin"
size_bytes = $alpha_size
sha256 = "$alpha_sha"
licence = "MIT"
licence_file = "LICENSE-BEAT-THIS.md"
source_url = "https://example.invalid/alpha.bin"
source_sha256 = "$alpha_sha"
converter = "none"
default_bundle = true
status = "ready"

[[model]]
id = "voices"
role = "voices"
file_name = "beta.bin"
size_bytes = $beta_size
sha256 = "$beta_sha"
licence = "MIT"
licence_file = "LICENSE-PRETRAINEDSED.md"
source_url = "https://example.invalid/beta.bin"
source_sha256 = "$beta_sha"
converter = "none"
default_bundle = true
status = "ready"
EOF

# 1. Verify valid directory passes.
assert_succeeds "verify-dir accepts valid files" \
    bash "$fetch" --manifest "$manifest" --verify-dir "$src" --release

# 2. Wrong checksum fails clearly.
wrong="$tmp/wrong"
mkdir -p "$wrong"
cp "$src/alpha.bin" "$src/beta.bin" "$wrong/"
printf 'X' | dd of="$wrong/alpha.bin" bs=1 seek=0 conv=notrunc status=none
out=$(bash "$fetch" --manifest "$manifest" --verify-dir "$wrong" --release 2>&1 || true)
if echo "$out" | grep -q "wrong checksum"; then ok "wrong checksum reports clear error"; else bad "wrong checksum message: $out"; fi
assert_fails "wrong checksum exits non-zero even with --allow-missing" \
    bash "$fetch" --manifest "$manifest" --verify-dir "$wrong" --allow-missing

# 3. Cut-off (truncated) file fails clearly.
cut="$tmp/cut"
mkdir -p "$cut"
head -c 5 "$src/alpha.bin" > "$cut/alpha.bin"
cp "$src/beta.bin" "$cut/beta.bin"
out=$(bash "$fetch" --manifest "$manifest" --verify-dir "$cut" --release 2>&1 || true)
if echo "$out" | grep -q "cut-off file"; then ok "cut-off file reports clear error"; else bad "cut-off message: $out"; fi
assert_fails "cut-off file exits non-zero even with --allow-missing" \
    bash "$fetch" --manifest "$manifest" --verify-dir "$cut" --allow-missing

# 4. Oversized file fails clearly.
big="$tmp/big"
mkdir -p "$big"
cp "$src/alpha.bin" "$big/alpha.bin"
printf 'extra' >> "$big/alpha.bin"
cp "$src/beta.bin" "$big/beta.bin"
out=$(bash "$fetch" --manifest "$manifest" --verify-dir "$big" --release 2>&1 || true)
if echo "$out" | grep -q "oversized file"; then ok "oversized file reports clear error"; else bad "oversized message: $out"; fi

# 5. Missing file fails in --release, notices and exits 0 in --allow-missing.
miss="$tmp/miss"
mkdir -p "$miss"
cp "$src/alpha.bin" "$miss/alpha.bin"
assert_fails "missing file fails in --release" \
    bash "$fetch" --manifest "$manifest" --verify-dir "$miss" --release
out=$(bash "$fetch" --manifest "$manifest" --verify-dir "$miss" --allow-missing 2>&1)
if echo "$out" | grep -q "NOTICE:"; then ok "missing file prints NOTICE with --allow-missing"; else bad "missing notice: $out"; fi

# 6. Missing asset archive fails in --release, notices and exits 0 in --allow-missing.
assert_fails "missing asset fails in --release" \
    bash "$fetch" --manifest "$manifest" --from-asset "$tmp/no-such-asset.tar.gz" --out "$tmp/out-miss" --release
out=$(bash "$fetch" --manifest "$manifest" --from-asset "$tmp/no-such-asset.tar.gz" --out "$tmp/out-miss" --allow-missing 2>&1)
if echo "$out" | grep -q "NOTICE:"; then ok "missing asset prints NOTICE with --allow-missing"; else bad "missing asset notice: $out"; fi

# 7. Folder without permissions fails clearly (when not running as root).
if [ "$(id -u)" -ne 0 ]; then
    locked="$tmp/locked"
    mkdir -p "$locked"
    cp "$src/alpha.bin" "$src/beta.bin" "$locked/"
    chmod 000 "$locked"
    assert_fails "folder without rights fails in --release" \
        bash "$fetch" --manifest "$manifest" --verify-dir "$locked" --release
    assert_fails "folder without rights fails even with --allow-missing" \
        bash "$fetch" --manifest "$manifest" --verify-dir "$locked" --allow-missing
    chmod 755 "$locked"
else
    echo "SKIP: permission test requires non-root uid"
fi

# 8. Build reproducible release asset tarball and stage from it.
asset_out="$tmp/asset-out"
assert_succeeds "build-asset creates release tarball" \
    bash "$build_asset" --manifest "$manifest" --dir "$src" --out "$asset_out"
if [ -s "$asset_out/test-dj-models.tar.gz" ] && [ -s "$asset_out/test-dj-models.tar.gz.sha256" ]; then
    ok "build-asset outputs tarball and .sha256"
else
    bad "build-asset outputs missing"
fi
relative_out() { (cd "$tmp" && bash "$build_asset" --manifest "$manifest" --dir "$src" --out asset-beside); }
assert_succeeds "build-asset takes a folder relative to the current one" relative_out
if cmp -s "$asset_out/test-dj-models.tar.gz" "$tmp/asset-beside/test-dj-models.tar.gz"; then
    ok "the archive is the same in both folders"
else
    bad "the archive differs or is missing"
fi
staged="$tmp/staged"
lic="$tmp/lic"
assert_succeeds "fetch-models unpacks and verifies asset tarball" \
    bash "$fetch" --manifest "$manifest" --from-asset "$asset_out/test-dj-models.tar.gz" --out "$staged" --copy-licences "$lic" --release
if [ -f "$staged/alpha.bin" ] && [ -f "$staged/beta.bin" ] && [ -f "$lic/LICENSE-BEAT-THIS.md" ] && [ -f "$lic/LICENSE-PRETRAINEDSED.md" ]; then
    ok "staged models and licences present"
else
    bad "staged models or licences missing"
fi

# 9. Tampered asset archive checksum is caught.
printf 'deadbeef  test-dj-models.tar.gz\n' > "$asset_out/test-dj-models.tar.gz.sha256"
assert_fails "tampered asset archive checksum fails" \
    bash "$fetch" --manifest "$manifest" --from-asset "$asset_out/test-dj-models.tar.gz" --out "$tmp/bad-staged" --release

# 10. Real repository manifest parses cleanly and all default models are pinned.
assert_succeeds "real packaging/models.toml --list works (default)" \
    bash "$fetch" --manifest "$repo/packaging/models.toml" --profile default --list
assert_succeeds "real packaging/models.toml --list works (small)" \
    bash "$fetch" --manifest "$repo/packaging/models.toml" --profile small --list
assert_fails "missing verify-dir fails in --release" \
    bash "$fetch" --manifest "$manifest" --verify-dir "$tmp/no-such-dir" --release
out=$(bash "$fetch" --manifest "$manifest" --verify-dir "$tmp/no-such-dir" --allow-missing 2>&1)
if echo "$out" | grep -q "NOTICE:"; then ok "missing verify-dir prints NOTICE with --allow-missing"; else bad "missing verify-dir notice: $out"; fi
mkdir -p "$tmp/empty"
assert_fails "real default profile fails in --release on empty dir" \
    bash "$fetch" --manifest "$repo/packaging/models.toml" --profile default --verify-dir "$tmp/empty" --release
out=$(bash "$fetch" --manifest "$repo/packaging/models.toml" --profile default --verify-dir "$tmp/empty" --allow-missing 2>&1)
if echo "$out" | grep -q "NOTICE:"; then ok "real default profile notices with --allow-missing"; else bad "real default notice: $out"; fi
if bash "$fetch" --manifest "$repo/packaging/models.toml" --profile default --list | awk -F'\t' '$4 !~ /^[0-9a-f]{64}$/ || $5 != "ready" { bad=1 } END { exit bad }'; then
    ok "real default profile models are all ready with 64-hex sha256"
else
    bad "real default profile has unpinned or non-ready model"
fi
# Also confirm an explicit empty asset dir with a pending-conversion model fails in --release and skips with notice in --allow-missing.
pending_manifest="$tmp/pending-models.toml"
cat > "$pending_manifest" <<EOF
[[model]]
id = "separator"
role = "separator"
file_name = "sep.onnx"
size_bytes = 100
sha256 = ""
licence = "MIT"
licence_file = "LICENSE-SCFORMER.md"
converter = "scformer-int8"
default_bundle = true
status = "pending-conversion"
EOF
assert_fails "pending-conversion fails in --release on existing dir" \
    bash "$fetch" --manifest "$pending_manifest" --profile default --verify-dir "$tmp/empty" --release
out=$(bash "$fetch" --manifest "$pending_manifest" --profile default --verify-dir "$tmp/empty" --allow-missing 2>&1)
if echo "$out" | grep -q "NOTICE:"; then ok "pending-conversion prints NOTICE with --allow-missing"; else bad "pending-conversion notice: $out"; fi

# 11. Path traversal in manifest file_name is rejected.
bad_manifest="$tmp/bad-models.toml"
cat > "$bad_manifest" <<EOF
[[model]]
id = "beats"
role = "beats"
file_name = "../escape.bin"
size_bytes = 1
sha256 = "$alpha_sha"
licence = "MIT"
licence_file = "LICENSE-BEAT-THIS.md"
converter = "none"
default_bundle = true
status = "ready"
EOF
assert_fails "path traversal file_name is rejected" \
    bash "$fetch" --manifest "$bad_manifest" --profile default --list

# 12. Unreachable source skips with NOTICE under --allow-missing (and fails in --release);
#     wrong checksum on download still fails even with --allow-missing;
#     non-HTTPS URL always fails; missing convert-spleeter.py skips under --allow-missing.
fake_bin="$tmp/fake-bin"
mkdir -p "$fake_bin"
cat > "$fake_bin/curl" <<'EOF'
#!/bin/sh
out=""
url=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) out=$2; shift 2 ;;
        -*) shift ;;
        *) url=$1; shift ;;
    esac
done
case "${FAKE_CURL_MODE:-fail}" in
    fail)
        exit 7
        ;;
    badsum)
        printf 'tampered-bytes' > "$out"
        exit 0
        ;;
    config-fail)
        case "$url" in
            *.yaml) exit 7 ;;
            *) printf 'fake-ckpt-bytes' > "$out"; exit 0 ;;
        esac
        ;;
    *)
        exit 1
        ;;
esac
EOF
chmod 755 "$fake_bin/curl"

up_out="$tmp/up-out"
mkdir -p "$up_out"
assert_fails "unreachable source fails in --release" \
    env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=fail \
    bash "$fetch" --manifest "$manifest" --profile default --from-upstream --out "$up_out" --release
out=$(env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=fail \
    bash "$fetch" --manifest "$manifest" --profile default --from-upstream --out "$up_out" --allow-missing 2>&1)
if echo "$out" | grep -q "NOTICE:"; then
    ok "unreachable source skips with NOTICE under --allow-missing"
else
    bad "unreachable source notice: $out"
fi
if [ -z "$(ls -A "$up_out" 2>/dev/null)" ]; then
    ok "unreachable source leaves no partial or staged files"
else
    bad "unreachable source left files in $up_out: $(ls -A "$up_out")"
fi

out=$(env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=badsum \
    bash "$fetch" --manifest "$manifest" --profile default --from-upstream --out "$up_out" --allow-missing 2>&1 || true)
if echo "$out" | grep -q "wrong checksum"; then
    ok "wrong checksum on download reports clear error"
else
    bad "wrong checksum on download message: $out"
fi
assert_fails "wrong checksum on download fails even with --allow-missing" \
    env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=badsum \
    bash "$fetch" --manifest "$manifest" --profile default --from-upstream --out "$up_out" --allow-missing

http_manifest="$tmp/http-models.toml"
cat > "$http_manifest" <<EOF
[[model]]
id = "beats"
role = "beats"
file_name = "alpha.bin"
size_bytes = $alpha_size
sha256 = "$alpha_sha"
licence = "MIT"
licence_file = "LICENSE-BEAT-THIS.md"
source_url = "http://example.invalid/alpha.bin"
source_sha256 = "$alpha_sha"
converter = "none"
default_bundle = true
status = "ready"
EOF
assert_fails "non-HTTPS source URL fails even with --allow-missing" \
    env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=fail \
    bash "$fetch" --manifest "$http_manifest" --profile default --from-upstream --out "$up_out" --allow-missing

sc_manifest="$tmp/sc-models.toml"
fake_ckpt_sha=$(printf 'fake-ckpt-bytes' | sha_of /dev/stdin 2>/dev/null || true)
if [ -z "$fake_ckpt_sha" ]; then
    printf 'fake-ckpt-bytes' > "$tmp/fake.ckpt"
    fake_ckpt_sha=$(sha_of "$tmp/fake.ckpt")
fi
cat > "$sc_manifest" <<EOF
[[model]]
id = "separator"
role = "separator"
file_name = "sep.onnx"
size_bytes = 100
sha256 = "$alpha_sha"
licence = "MIT"
licence_file = "LICENSE-SCFORMER.md"
source_url = "https://example.invalid/model.ckpt"
source_sha256 = "$fake_ckpt_sha"
config_url = "https://example.invalid/model.yaml"
config_sha256 = "$beta_sha"
converter = "scformer-int8"
default_bundle = true
status = "ready"
EOF
fake_conv="$tmp/fake-conv"
mkdir -p "$fake_conv" "$tmp/fake-msst"
printf '# placeholder\n' > "$fake_conv/convert-scformer.py"
out=$(env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=config-fail \
    bash "$fetch" --manifest "$sc_manifest" --profile default --from-upstream \
    --converter-dir "$fake_conv" --msst "$tmp/fake-msst" --out "$up_out" --allow-missing 2>&1)
if echo "$out" | grep -q "config download failed"; then
    ok "scformer config download failure skips with NOTICE under --allow-missing"
else
    bad "scformer config download failure notice: $out"
fi

sp_manifest="$tmp/sp-models.toml"
cat > "$sp_manifest" <<EOF
[[model]]
id = "separator-small"
role = "separator-small"
file_name = "spleeter.bin"
size_bytes = 100
sha256 = "$alpha_sha"
licence = "MIT"
licence_file = "LICENSE-SPLEETER.md"
source_url = "https://example.invalid/2stems.tar.gz"
source_sha256 = "$alpha_sha"
converter = "spleeter-f16"
default_bundle = false
status = "ready"
EOF
assert_fails "missing convert-spleeter.py fails in --release" \
    env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=fail \
    bash "$fetch" --manifest "$sp_manifest" --profile small --from-upstream \
    --converter-dir "$fake_conv" --out "$up_out" --release
out=$(env PATH="$fake_bin:$PATH" FAKE_CURL_MODE=fail \
    bash "$fetch" --manifest "$sp_manifest" --profile small --from-upstream \
    --converter-dir "$fake_conv" --out "$up_out" --allow-missing 2>&1)
if echo "$out" | grep -q "convert-spleeter.py"; then
    ok "missing convert-spleeter.py skips with NOTICE under --allow-missing"
else
    bad "missing convert-spleeter.py notice: $out"
fi

echo
echo "RESULT: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
