#!/bin/bash
# The drop-in proof: our crates copied into a clean Chilpa checkout, added to its
# workspace, built and tested there with Chilpa's own lints and deny rules.
#
#   drop-in.sh              every crate of ours together, exactly as scripts/setup.sh does it
#   drop-in.sh CRATE        only CRATE (and the crates of ours it depends on); the lock
#                           is then refreshed by cargo, so the crate is proven not to
#                           need the others
#   drop-in.sh --list                  print the crates (one per line) and stop
#   drop-in.sh --check-names DIR     fail if any crate name of ours exists in DIR
#   drop-in.sh --same-tests CRATE DIR CLEAN [CARGO-TEST-OPTION...]   run Chilpa's own tests of CRATE in DIR; when
#                           some fail, fail unless the same ones fail in CLEAN, a checkout without our patches
#
# Environment:
#   CHILPA_URL   where to clone Chilpa from (default https://github.com/vicrodh/chilpa)
#   WORK         scratch directory (default: a new one under $RUNNER_TEMP or /tmp)
#   SKIP_DENY=1  do not run cargo deny (a host without it)
#   SHAKY_RUNS, SHAKY_SECONDS   how often, and how long for all tests of a crate together, a test that failed in
#                only one of two runs with our patches is repeated without them (default 200 times, 600 seconds)
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
cd "$repo"

# The Chilpa commit is read from the root Cargo.toml, the one place it is written first.
rev=$(sed -n 's/^chilpa-api = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
test -n "$rev" || { echo "drop-in: no Chilpa rev in Cargo.toml" >&2; exit 2; }

# Our crates: crates/*, the layout Chilpa uses.
# Only chiltuipa and chilpa-* count; a crate named anything else is not one of ours.
list_crates() {
    local d
    for d in crates/*/; do
        [ -f "$d/Cargo.toml" ] || continue
        d=${d%/}
        echo "${d##*/}"
    done | sort -u
}
crate_dir() { echo "crates/$1"; }

# Stop before scripts/setup.sh copies anything if Chilpa already has a crate with one of our names.
check_names() {
    local target=$1 ours c bad=0
    [ -d "$target" ] || { echo "drop-in: $target is not a directory" >&2; exit 2; }
    ours=$(list_crates)
    for c in $ours; do
        if [ -e "$target/crates/$c" ]; then
            echo "drop-in: name collision: '$c' already exists in Chilpa at crates/$c" >&2
            bad=1
        fi
        if [ -f "$target/Cargo.lock" ] && grep -qxF "name = \"$c\"" "$target/Cargo.lock"; then
            echo "drop-in: name collision: '$c' already exists in Chilpa's Cargo.lock" >&2
            bad=1
        fi
    done
    [ "$bad" = 0 ] || exit 1
}

# The programs cargo starts here have no way to a real service (Chilpa asks other builds to keep their tests away
# from its own, #319): this tree does not read our .cargo/config.toml. Cargo's own downloads do not read [env].
no_services=(--config 'env.HTTPS_PROXY="http://127.0.0.1:9"' --config 'env.NO_PROXY="127.0.0.1,localhost,::1"')

# say LEVEL TEXT: on the terminal, and on GitHub also as an annotation, which can be read without the log.
say() {
    printf 'drop-in: %s\n' "$2" >&2
    [ "${GITHUB_ACTIONS:-}" = true ] || return 0
    local text=${2//'%'/%25}
    text=${text//$'\r'/}
    printf '::%s title=drop-in::%s\n' "$1" "${text//$'\n'/%0A}"
}
# Chilpa's own tests of a crate our patches change. A test that fails without our patches too is no fault of
# theirs, and is named in a warning; every other failure, and a run without a verdict, is an error. When a test
# fails only with our patches, all run with them once more: one that fails again is an error. One that failed in
# only one of the two runs is repeated alone without our patches, until it fails there too (a warning) or the runs
# or the time are used up (an error: nothing shows that it is Chilpa's own).
# The clean tree builds in a directory of its own, also when the caller sets CARGO_TARGET_DIR: cargo knows a crate of
# a workspace by its path in it and its file times, so in a shared one a tree could run what the other one built.
same_tests() {
    local crate=$1 patched=$2 clean=$3 logs ours theirs new again ended shaky name unproven='' proven='' deadline runs outcome
    shift 3
    local which=("$@") alone=()
    # The tests of the facade share one profile: they run as Chilpa runs them, one at a time in a profile of their own.
    [ "$crate" != chilpa-api ] || alone=(python3 scripts/run-api-tests-isolated.py --)
    logs=$(mktemp -d "${RUNNER_TEMP:-/tmp}/same-tests.XXXXXX")
    # in_tree DIR COMMAND...: runs it in DIR, with a build directory of its own when DIR is the clean tree.
    in_tree() {
        cd "$1" || return
        [ "$1" != "$clean" ] || export CARGO_TARGET_DIR="$PWD/target"
        shift
        "$@"
    }
    own_tests() { (in_tree "$1" "${alone[@]}" cargo "${no_services[@]}" test --locked --no-fail-fast --color never -p "$crate" "${which[@]}") 2>&1 | tee "$2"; }
    # By their lines, and by the list at the end: what a test prints can stand between its name and FAILED.
    failed() {
        { sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$1" | sed 's/ - should panic$//'
          awk '/^failures:$/ { n = 0; on = 1; next } on && /^    [^ ]+$/ { name[n++] = $1 } /^test result: / { for (i = 0; i < n; i++) print name[i]; n = on = 0 }' "$1"
        } | sort -u
    }
    finished() { grep -c '^test result: ' "$1" || true; }
    why() {
        local said
        said=$(grep -E -A4 '^error|panicked at|^test .* FAILED$' "$1" | head -n 60 | cut -c1-300 || true)
        if [ -n "$said" ]; then echo "$said"; else tail -n 5 "$1" | cut -c1-300; fi
    }
    # alone_in_clean NAME: repeats one test without our patches and sets runs (those with a verdict) and outcome.
    alone_in_clean() {
        local left status
        runs=0 outcome=passed
        while [ "$runs" -lt "${SHAKY_RUNS:-200}" ]; do
            left=$((deadline - SECONDS))
            [ "$left" -gt 0 ] || { outcome="the time was up"; return 0; }
            status=0
            (in_tree "$clean" timeout -k 10 "$left" "${alone[@]}" cargo "${no_services[@]}" test --locked --no-fail-fast --color never -p "$crate" "${which[@]}" -- --exact "$1") > "$logs/alone" 2>&1 || status=$?
            if [ "$status" = 0 ] && grep -qE '^test result: ok\. [1-9][0-9]* passed' "$logs/alone"; then
                runs=$((runs + 1))
            elif [ "$status" != 0 ] && grep -qxF -- "$1" <<< "$(failed "$logs/alone")"; then
                runs=$((runs + 1)) outcome=failed
                cat "$logs/alone" >> "$logs/proof"
                return 0
            elif [ "$status" = 124 ] || [ "$status" = 137 ]; then
                outcome="the time was up"; return 0
            else
                outcome="no verdict: $(why "$logs/alone")"; return 0
            fi
        done
    }
    if own_tests "$patched" "$logs/ours"; then return 0; fi
    ours=$(failed "$logs/ours")
    if [ -z "$ours" ]; then
        say error "the tests of $crate gave no verdict with our patches:"$'\n'"$(why "$logs/ours")"
        return 1
    fi
    # Said before the further runs: they take minutes, and a job that is stopped meanwhile still names the test.
    say notice "tests of $crate that failed with our patches; they now run without them, and the verdict follows (none below: the job was stopped before it):"$'\n'"$ours"$'\n'"$(why "$logs/ours")"
    echo "== the same tests without our patches"
    own_tests "$clean" "$logs/theirs" || true
    if [ "$(finished "$logs/ours")" != "$(finished "$logs/theirs")" ]; then
        say error "the tests of $crate did not all finish, with our patches or without:"$'\n'"$(why "$logs/ours")"$'\n'"without:"$'\n'"$(why "$logs/theirs")"
        return 1
    fi
    theirs=$(failed "$logs/theirs")
    new=$(comm -23 <(echo "$ours") <(echo "$theirs"))
    if [ -n "$new" ]; then
        echo "== the same tests with our patches once more"
        ended=0
        own_tests "$patched" "$logs/again" || ended=$?
        again=$(failed "$logs/again")
        if [ -n "$(comm -12 <(echo "$new") <(echo "$again") | grep . || true)" ] || { [ "$ended" != 0 ] && [ -z "$again" ]; } \
            || [ "$(finished "$logs/ours")" != "$(finished "$logs/again")" ]; then
            say error "tests of $crate that fail only with our patches:"$'\n'"$new"$'\n'"$(why "$logs/ours")"
            return 1
        fi
        # Those of the second run too: a test that failed only there is no better known.
        shaky=$(comm -23 <(printf '%s\n' "$new" "$again" | grep . | sort -u) <(echo "$theirs"))
        deadline=$((SECONDS + ${SHAKY_SECONDS:-600}))
        : > "$logs/proof"
        while IFS= read -r name; do
            echo "== $name alone, without our patches, until it fails"
            alone_in_clean "$name" < /dev/null
            if [ "$outcome" = failed ]; then
                proven+="$name (failed in 1 of 2 runs with our patches, in 1 of $runs without)"$'\n'
            else
                unproven+="$name (failed in 1 of 2 runs with our patches, in 0 of $runs without: $outcome)"$'\n'
            fi
        done <<< "$shaky"
        if [ -n "$unproven" ]; then
            say error "tests of $crate that failed once with our patches and then passed with them, or the other way round (they fail now and then; not proven to be Chilpa's own):"$'\n'"$unproven$(why "$logs/ours")"$'\n'"$(why "$logs/again")"
            return 1
        fi
        say warning "tests of $crate that fail now and then, in Chilpa without our patches too:"$'\n'"$proven$(why "$logs/proof")"
        ours=$(comm -12 <(echo "$ours") <(echo "$theirs"))
        [ -n "$ours" ] || return 0
    fi
    say warning "tests of $crate that fail in Chilpa without our patches too:"$'\n'"$ours"$'\n'"$(why "$logs/theirs")"
}

if [ "${1:-}" = "--list" ]; then list_crates; exit 0; fi
if [ "${1:-}" = "--check-names" ]; then check_names "${2:?usage: $0 --check-names CHILPA_DIR}"; exit 0; fi
if [ "${1:-}" = "--same-tests" ]; then
    [ $# -ge 4 ] || { echo "usage: $0 --same-tests CRATE CHILPA_DIR CLEAN_DIR [CARGO-TEST-OPTION...]" >&2; exit 2; }
    same_tests "${@:2}"
    exit
fi
only=${1:-}

work=${WORK:-$(mktemp -d "${RUNNER_TEMP:-/tmp}/drop-in.XXXXXX")}
chilpa="$work/chilpa"
rm -rf "$chilpa"
git clone --quiet "${CHILPA_URL:-https://github.com/vicrodh/chilpa}" "$chilpa"
# The short rev of Cargo.toml, in full: one commit, not a prefix that could match two.
rev=$(git -C "$chilpa" rev-parse --verify --quiet "${rev}^{commit}") || { echo "drop-in: $rev is not a commit of Chilpa" >&2; exit 2; }
git -C "$chilpa" checkout --quiet "$rev"
pristine=$(git -C "$chilpa" rev-parse HEAD)

# Refuse to overwrite or collide with a crate Chilpa already has.
check_names "$chilpa"

# The user's path: scripts/setup.sh itself (checks the pin out, applies scripts/patches/, copies crates).
sh "$repo/scripts/setup.sh" "$chilpa"

ours=$(list_crates)
for c in $ours; do
    test -f "$chilpa/crates/$c/Cargo.toml" || { echo "drop-in: scripts/setup.sh did not put $c into crates/" >&2; exit 1; }
done

keep=$ours
if [ -n "$only" ]; then
    echo "$ours" | grep -qxF -- "$only" || { echo "drop-in: $only is not one of our crates" >&2; exit 2; }
    # $only and, transitively, the crates of ours it names as dependencies.
    keep=$only
    while :; do
        more=$keep
        for k in $keep; do
            for c in $ours; do
                if grep -Eq -- "^${c}([ .=]|$)" "$chilpa/crates/$k/Cargo.toml"; then more="$more
$c"; fi
            done
        done
        more=$(echo "$more" | sort -u)
        [ "$more" = "$(echo "$keep" | sort -u)" ] && break
        keep=$more
    done
    for c in $ours; do
        echo "$keep" | grep -qxF -- "$c" && continue
        rm -rf "$chilpa/crates/$c"
        sed -i "\#^ *\"crates/$c\",\$#d" "$chilpa/Cargo.toml"
    done
    # The other crates' lock entries are gone with them; cargo prunes and, for a crate
    # whose patch hunks name dependencies the lock lacks, adds them. Nothing is upgraded.
    (cd "$chilpa" && cargo metadata --format-version 1 >/dev/null)
    # The patch carries the texts of all our crates. Those of the crates taken out leave the catalogs the way
    # Chilpa removes them, with its own tool; a text of the crates kept that the patch lacks is still a fault.
    texts=$(cd "$chilpa" && tools/i18n/extract 2>&1) || { echo "$texts" >&2; exit 1; }
    echo "${texts%%$'\n'*}"
    if echo "$texts" | grep -qE "[^0-9](0*[1-9][0-9]*) new"; then
        echo "drop-in: the catalogs in scripts/patches/ lack texts of $only:" >&2
        echo "$texts" >&2
        exit 1
    fi
    # The texts of Chilpa's own that the catalogs lost (by the set of texts: lost-texts.sh, with its own test).
    if lost=$("$repo/.github/scripts/lost-texts.sh" "$chilpa"); then :; else
        echo "$lost" >&2
        echo "drop-in: the catalogs lost texts of Chilpa's own" >&2
        exit 1
    fi
    echo "drop-in: only $(echo $keep | tr '\n' ' ')"
fi

cd "$chilpa"

# 1. The rule of the layers: no terminal code in a chilpa-chiltuipa-* core crate (ADR-001; chilpa-chiltuipa-tui-* are the terminal ones).
echo "== no terminal code in the core crates"
bad=0
for c in $keep; do
    case "$c" in chiltuipa|chilpa-chiltuipa-tui-*) continue ;; esac   # the terminal crates
    if grep -rnE '\b(ratatui|crossterm|ratatui_image|ratatui-image)\b' "crates/$c/Cargo.toml" "crates/$c/src" "crates/$c/tests" 2>/dev/null; then
        echo "drop-in: $c is a core crate and uses terminal code" >&2
        bad=1
    fi
done
[ "$bad" = 0 ]

# 2. Build and test each crate in Chilpa's tree, on Chilpa's lock.
for c in $keep; do
    echo "== cargo test --locked -p $c"
    cargo "${no_services[@]}" test --locked -p "$c"
done
# 0004-speakers-next-song.patch changes Chilpa's casting: it breaks none of Chilpa's own tests of it.
if [ -z "$only" ]; then
    echo "== cargo test --locked -p chilpa-cast, and the casting and queue tests of chilpa-api (Chilpa's own tests, with our patch)"
    rm -rf "$work/clean"; git worktree prune
    git worktree add --quiet --detach "$work/clean" "$pristine"
    same_tests chilpa-cast "$chilpa" "$work/clean"
    # Every file of its tests that casts, by name, so that one added upstream is taken too. Not its unit tests:
    # building them needs more memory than a runner may have.
    casts=(--test queue)
    for f in crates/chilpa-api/tests/cast*.rs; do f=${f##*/}; casts+=(--test "${f%.rs}"); done
    same_tests chilpa-api "$chilpa" "$work/clean" "${casts[@]}"
    rm -rf "$work/clean"; git worktree prune
fi

# 3. Chilpa's own cheap lints (its dependency graph rules, its catalogs, its licences).
echo "== tools/lint/fast"
tools/lint/fast

# 4. Chilpa's cargo deny rules, when it has any. Chilpa's own pin carries advisories of
#    its own (and yanked crates, which change by the day), so only what OUR crates add
#    counts: the errors of the tree with them, minus the errors of the clean pin.
if [ -f deny.toml ] && [ "${SKIP_DENY:-0}" != 1 ]; then
    echo "== cargo deny (only what our crates add)"
    # One line per error: code, message, the crate it names, what it points at. Crates and
    # versions, not line numbers, so the same fault in the clean pin and here is the same line.
    deny() {
        local out; out=$(cargo deny --locked --format json --manifest-path "$1/Cargo.toml" check --config "$1/deny.toml" advisories bans licenses sources 2>&1) || true
        # A run that did not reach a verdict (bad option, no network for the advisory db) is a failure, not a pass.
        echo "$out" | jq -e 'select(.type == "summary")' >/dev/null 2>&1 || { echo "$out" | tail -20 >&2; echo "drop-in: cargo deny gave no verdict" >&2; exit 1; }
        echo "$out" | jq -r 'select(.type == "diagnostic" and .fields.severity == "error") | .fields
            | "\(.code): \(.message) [\((.graphs // []) | map(.Krate.name + " " + .Krate.version) | join(", "))] \((.labels // []) | map(.span) | unique | join(" "))"' | sort -u
    }
    rm -rf "$work/clean"; git worktree prune
    git worktree add --quiet --detach "$work/clean" "$pristine"
    deny "$work/clean" > "$work/deny-clean.txt"
    deny "$chilpa" > "$work/deny-ours.txt"
    added=$(comm -13 "$work/deny-clean.txt" "$work/deny-ours.txt")
    known="$repo/.github/drop-in-known.txt"
    grep -vE '^(#|$)' "$known" | sort -u > "$work/known.txt" || true
    new=$(echo "$added" | grep -vxFf "$work/known.txt" | grep . || true)
    stale=$(comm -23 "$work/known.txt" <(echo "$added" | sort -u) | grep . || true)
    # Known faults belong to the run of every crate together; a crate alone may lack some.
    [ -n "$only" ] && stale=
    if [ -n "$new" ] || [ -n "$stale" ]; then
        [ -n "$new" ] && { echo "drop-in: cargo deny finds, because of our crates, and not in .github/drop-in-known.txt:" >&2; echo "$new" >&2; }
        [ -n "$stale" ] && { echo "drop-in: listed in .github/drop-in-known.txt but no longer found, delete the line:" >&2; echo "$stale" >&2; }
        exit 1
    fi
    echo "cargo deny: nothing added by our crates ($(wc -l < "$work/deny-clean.txt") errors are Chilpa's own)"
    rm -rf "$work/clean"; git worktree prune
fi

# 5. Nothing of Chilpa changed beyond what the patches carry.
echo "== only the allowed files changed"
allowed_tracked='^(Cargo\.toml|Cargo\.lock|tools/lint/arquitectura|tools/lint/permitidas-idioma\.txt|crates/chilpa-i18n/translations/[A-Za-z_]+/LC_MESSAGES/chilpa\.po'
# The files of 0004-speakers-next-song.patch, by name: another file of Chilpa's is still a fault.
allowed_tracked+='|crates/chilpa-cast/src/(lib|chromecast|media_server|dlna/mod|dlna/device)\.rs|crates/chilpa-api/src/(queue|casting/mod|casting/worker|casting/direct)\.rs)$'
unexpected=$(git status --porcelain --untracked-files=all | sed 's/^...//' | while read -r f; do
    case "$f" in
        crates/*)
            c=${f#crates/}; c=${c%%/*}
            echo "$keep" | grep -qxF -- "$c" && continue ;;
    esac
    echo "$f" | grep -Eq "$allowed_tracked" || echo "$f"
done)
if [ -n "$unexpected" ]; then
    echo "drop-in: files changed that the patches do not carry:" >&2
    echo "$unexpected" >&2
    exit 1
fi
# Cargo.toml, the architecture list and the list of words may only gain lines, never lose or change one.
for f in Cargo.toml tools/lint/arquitectura tools/lint/permitidas-idioma.txt; do
    if git diff -U0 -- "$f" | grep -E '^-[^-]' >/dev/null; then
        echo "drop-in: $f lost or changed a line of Chilpa's" >&2
        git diff -U0 -- "$f" | grep -E '^-[^-]' >&2
        exit 1
    fi
done
# The pin itself did not move.
[ "$(git rev-parse HEAD)" = "$pristine" ] || { echo "drop-in: Chilpa's HEAD moved" >&2; exit 1; }
echo "drop-in: ok ($(echo $keep | tr '\n' ' '))"
