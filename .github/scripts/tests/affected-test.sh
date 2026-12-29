#!/bin/bash
# Tests of affected.sh: every skip has a twin that must run. Run from the repository root.
set -uo pipefail
tool=$PWD/.github/scripts/affected.sh
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failures=0

# check NAME EVENT FOR WANT-RUN "files..."
check() {
    local name=$1 event=$2 for=$3 want=$4; shift 4
    printf '%s\n' "$@" > "$work/files"
    : > "$work/out"
    EVENT_NAME=$event CHANGED_FILES_FILE=$work/files GITHUB_OUTPUT=$work/out "$tool" --for "$for" > "$work/log" 2>&1
    if grep -qx "run=$want" "$work/out"; then echo "ok:   $name"
    else echo "FAIL: $name (wanted run=$want)"; cat "$work/out" "$work/log"; failures=$((failures + 1)); fi
}
check "docs only skips"                  pull_request all false docs/guide.md changelog/1-a.md README.md
check "not affected says so"             pull_request all false docs/guide.md
grep -q "not affected" "$work/log" || { echo "FAIL: log has no 'not affected'"; failures=$((failures + 1)); }
check "lower crate runs itself"          pull_request chilpa-chiltuipa-media true crates/chilpa-chiltuipa-media/src/lib.rs
check "lower crate runs the dependent"   pull_request chiltuipa true crates/chilpa-chiltuipa-media/src/lib.rs
check "unrelated crate skips"            pull_request chilpa-chiltuipa-remote false crates/chilpa-chiltuipa-media/src/lib.rs
check "dependent change skips the lower" pull_request chilpa-chiltuipa-media false crates/chiltuipa/src/main.rs
check "all variant runs on any crate"    pull_request all true crates/chilpa-chiltuipa-remote/src/lib.rs
check "lock file runs everything"        pull_request chilpa-chiltuipa-remote true Cargo.lock
check "root manifest runs everything"    pull_request chilpa-chiltuipa-remote true Cargo.toml
check "workflow runs everything"         pull_request chilpa-chiltuipa-remote true .github/workflows/ci.yml
check "script runs everything"           pull_request chilpa-chiltuipa-remote true .github/scripts/affected.sh
check "patches run everything"           pull_request chilpa-chiltuipa-remote true scripts/patches/a.patch
check "deny.toml runs everything"        pull_request chilpa-chiltuipa-remote true deny.toml
check "scripts/setup.sh runs everything"         pull_request chilpa-chiltuipa-remote true scripts/setup.sh
check "rust-toolchain runs everything"           pull_request chilpa-chiltuipa-remote true rust-toolchain
check "rust-toolchain.toml runs everything"      pull_request chilpa-chiltuipa-remote true rust-toolchain.toml
check ".cargo/* runs everything"                 pull_request chilpa-chiltuipa-remote true .cargo/config.toml
check "tools/* runs everything"                  pull_request chilpa-chiltuipa-remote true tools/lint/fast
check "root tests/* runs everything"             pull_request chilpa-chiltuipa-remote true tests/foo.rs
check "rename between crates runs both"          pull_request chilpa-chiltuipa-media true crates/chilpa-chiltuipa-remote/src/a.rs crates/chilpa-chiltuipa-media/src/a.rs
check "rename from docs into crate runs crate"   pull_request chilpa-chiltuipa-media true docs/old.md crates/chilpa-chiltuipa-media/src/new.rs
check "rename from docs into crate skips other"  pull_request chilpa-chiltuipa-remote false docs/old.md crates/chilpa-chiltuipa-media/src/new.rs
check "unknown crate name runs"                  pull_request no-such-crate true crates/chilpa-chiltuipa-media/src/lib.rs
check "unknown crate name runs on docs only"     pull_request no-such-crate true docs/guide.md
check "chain A->B->C: A runs A"                  pull_request chilpa-chiltuipa-open true crates/chilpa-chiltuipa-open/src/lib.rs
check "chain A->B->C: A runs B"                  pull_request chilpa-chiltuipa-radio true crates/chilpa-chiltuipa-open/src/lib.rs
check "chain A->B->C: A runs C"                  pull_request chilpa-chiltuipa-tui-radio true crates/chilpa-chiltuipa-open/src/lib.rs
check "chain A->B->C: A runs D (chiltuipa)"      pull_request chiltuipa true crates/chilpa-chiltuipa-open/src/lib.rs
check "chain A->B->C: A skips unrelated"         pull_request chilpa-chiltuipa-media false crates/chilpa-chiltuipa-open/src/lib.rs
check "nested md in a crate is a crate"  pull_request chilpa-chiltuipa-remote true crates/chilpa-chiltuipa-remote/README.md
check "push runs everything"             push chilpa-chiltuipa-remote true docs/guide.md
check "schedule runs everything"         schedule chilpa-chiltuipa-remote true docs/guide.md
check "empty file list runs everything"  pull_request chilpa-chiltuipa-remote true ""

# API rename path: gh --jq must read previous_filename as well as filename.
mkdir -p "$work/bin"
cat > "$work/bin/gh" <<'EOF'
#!/bin/sh
jq_expr=""
while [ $# -gt 0 ]; do
    if [ "$1" = "--jq" ]; then jq_expr=$2; shift 2; else shift; fi
done
printf '[{"filename":"docs/new.md","previous_filename":"crates/chilpa-chiltuipa-media/src/old.rs"}]\n' | jq -r "$jq_expr"
EOF
chmod +x "$work/bin/gh"
for pair in "chilpa-chiltuipa-media:true" "chilpa-chiltuipa-remote:false"; do
    c=${pair%%:*}; want=${pair#*:}
    : > "$work/out"
    PATH="$work/bin:$PATH" EVENT_NAME=pull_request GITHUB_REPOSITORY=example/repo PR_NUMBER=1 GITHUB_OUTPUT=$work/out "$tool" --for "$c" > "$work/log" 2>&1
    if grep -qx "run=$want" "$work/out"; then echo "ok:   API rename reads previous_filename ($c -> run=$want)"
    else echo "FAIL: API rename ($c, wanted run=$want)"; cat "$work/out" "$work/log"; failures=$((failures + 1)); fi
done

# Nested workspace members: the longest matching directory prefix wins.
cat > "$work/bin/cargo" <<'EOF'
#!/bin/sh
cat <<'JSON'
{"workspace_root":"/w","packages":[
  {"name":"outer","manifest_path":"/w/crates/outer/Cargo.toml","dependencies":[]},
  {"name":"inner","manifest_path":"/w/crates/outer/inner/Cargo.toml","dependencies":[]},
  {"name":"real-name","manifest_path":"/w/crates/wrong-dir/Cargo.toml","dependencies":[]}
]}
JSON
EOF
chmod +x "$work/bin/cargo"
printf '%s\n' crates/outer/inner/src/lib.rs > "$work/files"
for pair in "inner:true" "outer:false" "wrong-dir:true"; do
    c=${pair%%:*}; want=${pair#*:}
    : > "$work/out"
    PATH="$work/bin:$PATH" EVENT_NAME=pull_request CHANGED_FILES_FILE=$work/files GITHUB_OUTPUT=$work/out "$tool" --for "$c" > "$work/log" 2>&1
    if grep -qx "run=$want" "$work/out"; then echo "ok:   nested/renamed member ($c -> run=$want)"
    else echo "FAIL: nested/renamed member ($c, wanted run=$want)"; cat "$work/out" "$work/log"; failures=$((failures + 1)); fi
done
[ "$failures" = 0 ] && echo "all passed" || { echo "$failures failed"; exit 1; }
