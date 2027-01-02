#!/bin/bash
# Tests of scripts/patches/join.py: two branches that each add a crate merge without a conflict and the result fits into
# Chilpa, and what is wrong in the files of a crate fails with a clear message.
# CHILPA_URL: where to clone Chilpa from (default https://github.com/vicrodh/chilpa). Needs git, python3 and cargo.
set -uo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/join-test.XXXXXX"); trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid
failures=0
expect() { # name want-exit want-text command...
    local name=$1 want=$2 text=$3 out got
    shift 3
    out=$("$@" 2>&1); got=$?
    if [ "$got" != "$want" ] || { [ -n "$text" ] && ! grep -qF -- "$text" <<< "$out"; }; then
        echo "FAIL: $name (exit $got, wanted $want, wanted text: $text)"
        echo "      output: $out"
        failures=$((failures + 1))
    else
        echo "ok:   $name"
    fi
}

# What Cargo does with versions, on two small locks: theirs is Chilpa's.
expect "the lock: Chilpa's versions stay, ours decide the rest" 0 "" python3 -B - "$repo/scripts/patches" <<'EOF2'
import sys
sys.path.insert(0, sys.argv[1])
import join

def lock(*packages):
    out = "version = 4\n"
    for name, version, source, dependencies in packages:
        out += f'\n[[package]]\nname = "{name}"\nversion = "{version}"\n'
        out += f'source = "{source}"\nchecksum = "{name}{version}"\n' if source else ""
        out += "dependencies = [\n" + "".join(f' "{d}",\n' for d in dependencies) + "]\n" if dependencies else ""
    return out

R, GIT = "registry", "git+https://chilpa.example?rev=1#1"
theirs = lock(("api", "0.1.0", None, ["old", "sys"]), ("old", "1.2.0", R, []), ("sys", "0.61.0", R, []))
ours = lock(
    ("api", "0.1.0", GIT, ["old", "sys 0.59.0"]),  # the same crate of Chilpa's, which took another version here
    ("mine", "0.1.0", None, ["api", "fresh", "old", "sys 0.60.0"]),
    ("fresh", "2.0.0-rc.1", R, ["old"]),
    ("old", "1.3.0", R, ["unused"]),               # Chilpa's 1.2.0 stays, and what only 1.3.0 needs stays out
    ("sys", "0.59.0", R, []),
    ("sys", "0.60.0", R, []),
    ("unused", "1.0.0", R, []),
)
wanted = lock(
    ("api", "0.1.0", None, ["old", "sys 0.61.0"]),
    ("fresh", "2.0.0-rc.1", R, ["old"]),
    ("mine", "0.1.0", None, ["api", "fresh", "old", "sys 0.60.0"]),
    ("old", "1.2.0", R, []),
    ("sys", "0.60.0", R, []),
    ("sys", "0.61.0", R, []),
)
got = join.merge_lock(theirs, ours, ["mine"], "git+https://chilpa.example")
assert got == wanted, got
# A feature that only we switch on brings its package into the entry of a crate Chilpa locks.
got = join.merge_lock(lock(("old", "1.2.0", R, [])),
                      lock(("mine", "0.1.0", None, ["old"]), ("more", "1.0.0", R, []), ("old", "1.2.0", R, ["more"])), ["mine"], GIT)
assert got == lock(("mine", "0.1.0", None, ["old"]), ("more", "1.0.0", R, []), ("old", "1.2.0", R, ["more"])), got
order = ["0.9.0", "0.10.0", "1.0.0-alpha", "1.0.0-alpha.2", "1.0.0-alpha.10", "1.0.0-rc.1", "1.0.0", "1.0.0+a"]
assert sorted(reversed(order), key=join.version_key) == order
for one, other, same in (("1.2.0", "1.9.0", True), ("1.0.0", "2.0.0", False), ("0.5.1", "0.5.9", True), ("0.5.1", "0.6.0", False),
                         ("0.0.1", "0.0.2", False), ("1.0.0-rc.1", "1.0.0", False)):
    assert join.compatible(one, other) is same, (one, other)
EOF2

git -c advice.detachedHead=false clone --quiet -- "${CHILPA_URL:-https://github.com/vicrodh/chilpa}" "$work/chilpa" || exit 1
git -C "$work/chilpa" checkout --quiet "$(sed -n 's/^git checkout --quiet //p' "$repo/scripts/setup.sh")" || exit 1

# This repository as it lies here, as the main branch of a new one.
mkdir "$work/repo"
(cd "$repo" && git ls-files -z --cached --others --exclude-standard | while IFS= read -r -d '' f; do [ ! -e "$f" ] || printf '%s\0' "$f"; done | tar -c --null -T -) | tar -x -C "$work/repo"
cd "$work/repo" || exit 1
git init --quiet -b main && git add -A && git commit --quiet -m main

add_crate() { # name text word: the crate on a branch of its own
    git checkout --quiet -b "add-$1" main
    mkdir -p "crates/$1/src" "scripts/patches/$1"
    cat > "crates/$1/Cargo.toml" <<EOF2
[package]
name = "$1"
version = "0.1.0"
edition.workspace = true
license.workspace = true
rust-version.workspace = true
description = "A crate of a test."
publish = false

[dependencies]
chilpa-i18n.workspace = true
EOF2
    printf '/// A text.\npub fn text() -> String {\n    chilpa_i18n::t("%s")\n}\n' "$2" > "crates/$1/src/lib.rs"
    printf '    # A crate of a test.\n    "%s": {"chilpa-i18n"},\n' "$1" > "scripts/patches/$1/arquitectura"
    printf '%s\n' "$3" > "scripts/patches/$1/words.txt"
    python3 -B scripts/patches/join.py --texts "$work/chilpa" > /dev/null
    # What cargo writes for it, without asking the network.
    python3 -B - "$1" <<'EOF2'
import pathlib, sys
sys.path.insert(0, "scripts/patches")
import join
path = pathlib.Path("Cargo.lock")
text = path.read_text()
packages = join.parse_lock(text)
packages[sys.argv[1], "0.1.0", None] = None, {k for k in packages if k[0] == "chilpa-i18n"}
path.write_text(join.render_lock(text.partition("\n[[package]]\n")[0], packages))
EOF2
    git add -A && git commit --quiet -m "$1"
}
one=chilpa-chiltuipa-lamp two=chilpa-chiltuipa-violet
add_crate $one "A lamp for the test" lampone
add_crate $two "A violet for the test" violettwo
git checkout --quiet main
expect "the first crate merges" 0 "" git merge --quiet --no-edit "add-$one"
expect "the second crate merges after it, without a conflict" 0 "" git merge --quiet --no-edit "add-$two"
expect "cargo takes the joined lock as it is" 0 "is complete" .github/scripts/drop-in-lock.sh --check "$work/chilpa"

assemble() { rm -rf "$work/tree"; cp -r "$work/chilpa" "$work/tree"; sh scripts/setup.sh "$work/tree"; }
expect "both go into Chilpa's tree" 0 "ready" assemble
expect "the texts are not written from a tree that has them" 1 "needs a clone of Chilpa without our crates" python3 -B scripts/patches/join.py --texts "$work/tree"
expect "and no catalog of a crate is lost" 0 "" git diff --quiet
expect "Chilpa's lint of the layers knows both" 0 "" "$work/tree/tools/lint/arquitectura"
expect "Chilpa's catalogs have both texts" 0 "every catalog lists them all" env -C "$work/tree" tools/i18n/extract --check
expect "no text of Chilpa's is lost" 0 "" .github/scripts/lost-texts.sh "$work/tree"
for want in "crates/chilpa-i18n/translations/de/LC_MESSAGES/chilpa.po:msgid \"A lamp for the test\"" "crates/chilpa-i18n/translations/de/LC_MESSAGES/chilpa.po:msgid \"A violet for the test\"" \
    "tools/lint/permitidas-idioma.txt:lampone" "tools/lint/permitidas-idioma.txt:violettwo" "Cargo.lock:name = \"$one\"" "Cargo.lock:name = \"$two\""; do
    expect "the tree has ${want#*:}" 0 "" grep -qxF -- "${want#*:}" "$work/tree/${want%%:*}"
done

# Mistakes: each on the merged tree, which is put back after it.
wrong() { expect "$1" 1 "$2" assemble; git checkout --quiet . && git clean -fdq; }
po() { printf '\nmsgid "%s"\nmsgstr "%s"\n' "$2" "$3" >> "scripts/patches/$1/de.po"; }
rm -r "scripts/patches/$one"; wrong "a crate without its folder" "the crate $one has no folder"
rm -r "crates/$one"; wrong "a folder without its crate" "scripts/patches/$one belongs to no crate"
cp "scripts/patches/$two/arquitectura" "scripts/patches/$one/"; wrong "the entry of another crate" "must hold the entry of $one and no other"
po $one "Shared shade" "Geteilt"; po $two "Shared shade" "Gemeinsam"; wrong "two crates with other words for one text" "$one and $two have other words for the text 'Shared shade'"
po $one "Albums" "Alben"; wrong "a text Chilpa has itself" "Chilpa has the text 'Albums' itself: take it out of $one"
cp "scripts/patches/$one/de.po" "scripts/patches/$one/xx.po"; wrong "a language Chilpa does not have" "Chilpa has no catalog xx"
git show main~1:Cargo.lock > Cargo.lock; wrong "a crate that is not in our lock" "not in our Cargo.lock: $two"
po $one "Shared shade" "Geteilt"; po $two "Shared shade" "Geteilt"; expect "two crates with the same words for one text" 0 "ready" assemble

[ "$failures" = 0 ] || { echo "$failures failed"; exit 1; }
