#!/bin/bash
# Tests of drop-in.sh --check-names: a crate name collision with Chilpa fails with a clear message.
# And of --same-tests, with a pretend cargo: only what our patches break fails.
set -uo pipefail
tool=$(cd "$(dirname "$0")/.." && pwd)/drop-in.sh
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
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
fresh() {
    rm -rf "$work/chilpa"
    mkdir -p "$work/chilpa/crates"
    printf '[[package]]\nname = "chilpa-core"\n' > "$work/chilpa/Cargo.lock"
}
fresh; expect "no collision" 0 "" "$tool" --check-names "$work/chilpa"
fresh; mkdir -p "$work/chilpa/crates/chilpa-radio"; expect "Chilpa's own chilpa-radio does not collide" 0 "" "$tool" --check-names "$work/chilpa"
fresh; mkdir -p "$work/chilpa/crates/chilpa-chiltuipa-radio"; expect "collision in crates/" 1 "name collision: 'chilpa-chiltuipa-radio' already exists in Chilpa at crates/chilpa-chiltuipa-radio" "$tool" --check-names "$work/chilpa"
fresh; printf '[[package]]\nname = "chilpa-chiltuipa-settings"\n' >> "$work/chilpa/Cargo.lock"; expect "collision in Cargo.lock" 1 "name collision: 'chilpa-chiltuipa-settings' already exists in Chilpa's Cargo.lock" "$tool" --check-names "$work/chilpa"
expect "missing directory" 2 "is not a directory" "$tool" --check-names "$work/no-such-dir"

# The pretend cargo prints the file "output" of the directory it runs in, and fails when that says so. After
# the first time there (or the number in "after") it prints "again" instead, when there is one. It writes down what
# it was asked, and where it was told to build.
mkdir -p "$work/bin" "$work/ours" "$work/clean"
cat > "$work/bin/cargo" <<'EOF'
#!/bin/bash
echo "$*" >> asked
echo "${CARGO_TARGET_DIR:-none}" >> built
said=output; [ "$(wc -l < asked)" -gt "$(cat after 2>/dev/null || echo 1)" ] && [ -e again ] && said=again
cat "$said"
! grep -qE "FAILED|^error" "$said"
EOF
chmod +x "$work/bin/cargo"
same() { env PATH="$work/bin:$PATH" RUNNER_TEMP="$work" GITHUB_ACTIONS=true "$tool" --same-tests chilpa-cast "$work/ours" "$work/clean"; }
good=$'test a ... ok\ntest b ... ok\ntest result: ok. 2 passed'
a_fails=$'test a ... FAILED\ntest b ... ok\ntest result: FAILED. 1 passed; 1 failed'
both_fail=$'test a ... FAILED\ntest b ... FAILED\ntest result: FAILED. 0 passed; 2 failed'
gives() { # with-our-patches without-them [with-our-patches-the-second-time [without-them-later after-how-many-times]]
    rm -f "$work"/*/asked "$work"/*/built "$work"/*/again "$work"/*/after
    echo "$1" > "$work/ours/output"; echo "$2" > "$work/clean/output"
    [ $# -lt 3 ] || echo "$3" > "$work/ours/again"
    [ $# -lt 4 ] || { echo "$4" > "$work/clean/again"; echo "$5" > "$work/clean/after"; }
}
gives "$good" "error: not to be run"; expect "all tests pass" 0 "test b ... ok" same
gives "$a_fails" "$good"; expect "a test fails only with our patches" 1 "::error title=drop-in::tests of chilpa-cast that fail only with our patches:%0Aa%0A" same
# A job stopped during the further runs still names the test: it is said before the first of them.
stopped() { # the pretend cargo never ends in the clean tree, and the whole is stopped there
    mkfifo "$work/clean/again"; echo 0 > "$work/clean/after"
    timeout 3 env PATH="$work/bin:$PATH" RUNNER_TEMP="$work" GITHUB_ACTIONS=true "$tool" --same-tests chilpa-cast "$work/ours" "$work/clean"
}
gives "$a_fails" "$good"; expect "a job stopped before the verdict names the test" 124 "::notice title=drop-in::tests of chilpa-cast that failed with our patches; they now run without them, and the verdict follows (none below: the job was stopped before it):%0Aa%0A" stopped
# A test that fails now and then: repeated alone without our patches until it fails there too.
asked() { [ "$(wc -l < "$work/$1/asked")" = "$2" ] || { echo "asked $(wc -l < "$work/$1/asked") times"; return 1; }; }
b_fails=$'test a ... ok\ntest b ... FAILED\ntest result: FAILED. 1 passed; 1 failed'
gives "$a_fails" "$good" "$good" "$a_fails" 3; expect "a shaky test fails without them too" 0 "::warning title=drop-in::tests of chilpa-cast that fail now and then, in Chilpa without our patches too:%0Aa (failed in 1 of 2 runs with our patches, in 1 of 3 without)" same
expect "the repeats stop at the first failure" 0 "" asked clean 4
expect "exactly that test is repeated" 0 "-p chilpa-cast -- --exact a" tail -n 1 "$work/clean/asked"
gives "$a_fails" "$good" "$good"; expect "a shaky test never fails without them" 1 "(they fail now and then; not proven to be Chilpa's own):%0Aa (failed in 1 of 2 runs with our patches, in 0 of 200 without: passed)" same
expect "it was repeated 200 times" 0 "" asked clean 201
gives "$a_fails" "$good" "$a_fails" "$a_fails" 1; expect "a test that fails each time with them is an error at once" 1 "that fail only with our patches:%0Aa%0A" same
expect "it is not repeated without them" 0 "" asked clean 1
gives "$a_fails" "$good" "$good" "$b_fails" 1; expect "another test fails in the repeats" 1 "a (failed in 1 of 2 runs with our patches, in 0 of 0 without: no verdict" same
gives "$a_fails" "$good" "$good" "test result: ok. 0 passed; 2 filtered out" 1; expect "the test is not there without them" 1 "in 0 of 0 without: no verdict" same
gives "$a_fails" "$good" "$b_fails" "$a_fails" 1; expect "a test that fails only in the second run is not let through" 1 "%0Ab (failed in 1 of 2 runs with our patches, in 0 of 0 without: no verdict" same
gives "$a_fails" "$good" "$b_fails" "$both_fail" 1; expect "two shaky tests fail without them too" 0 "%0Ab (failed in 1 of 2 runs with our patches, in 1 of 1 without)" same
gives "$both_fail" "$b_fails" "$b_fails" "$a_fails" 1; expect "one is shaky and one fails without them each time" 0 "that fail in Chilpa without our patches too:%0Ab%0A" same
gives "$a_fails" "$good" "$good"; expect "no time for a repeat" 1 "in 0 of 0 without: the time was up" env SHAKY_SECONDS=0 PATH="$work/bin:$PATH" RUNNER_TEMP="$work" GITHUB_ACTIONS=true "$tool" --same-tests chilpa-cast "$work/ours" "$work/clean"
# The caller sets one build directory, as the workflow does: the two trees never share it, in no run.
shared() { env CARGO_TARGET_DIR="$work/shared" PATH="$work/bin:$PATH" RUNNER_TEMP="$work" "$tool" --same-tests "$1" "$work/ours" "$work/clean"; }
built() { [ "$(sort "$work/$1/built" | uniq -c | xargs)" = "$2 $3" ] || { echo "built in: $(cat "$work/$1/built")"; return 1; }; }
gives "$a_fails" "$good" "$good" "$a_fails" 3; expect "a shaky test, with a build directory set by the caller" 0 "in 1 of 3 without" shared chilpa-cast
expect "both runs with our patches build in the caller's directory" 0 "" built ours 2 "$work/shared"
expect "every run without them builds in the clean tree's own" 0 "" built clean 4 "$work/clean/target"
panics=$'test a - should panic ... FAILED\ntest b ... ok\ntest result: FAILED. 1 passed; 1 failed'
gives "$panics" "$good" "$good" "$panics" 1; expect "a test that should panic is repeated by its name" 0 "%0Aa (failed in 1 of 2 runs with our patches, in 1 of 1 without)" same
expect "its name is without the mark" 0 "-- --exact a" tail -n 1 "$work/clean/asked"
gives "$a_fails" "$good" "error: could not compile"; expect "the second run has no verdict" 1 "that fail only with our patches:%0Aa%0A" same
gives "$a_fails" "$a_fails"; expect "a test fails without them too" 0 "::warning title=drop-in::tests of chilpa-cast that fail in Chilpa without our patches too:%0Aa%0A" same
gives "$both_fail" "$a_fails"; expect "one more test fails with them" 1 "that fail only with our patches:%0Ab%0A" same
gives "error[E0063]: missing field" "$good"; expect "it does not build with our patches" 1 "gave no verdict with our patches:%0Aerror[E0063]: missing field" same
gives "no bus for the tests: FAILED to start" "$good"; expect "it does not start, for a reason of its own" 1 "gave no verdict with our patches:%0Ano bus for the tests" same
gives "$a_fails" "error: could not compile"; expect "it does not build without them" 1 "did not all finish" same
gives "$a_fails"$'\nerror: 100% gone' "$good"$'\n'"$good"; expect "a test program ended early" 1 "100%25 gone" same
torn=$'test a ... [trace] on\nFAILED\ntest b ... ok\n\nfailures:\n\n---- a stdout ----\n    odd\n\nfailures:\n    a\n\ntest result: FAILED. 1 passed; 1 failed'
gives "$torn" "$good"; expect "a line torn by what the test prints" 1 "that fail only with our patches:%0Aa%0A" same
mkdir -p "$work/ours/scripts" "$work/clean/scripts"
printf 'import subprocess, sys\nprint("isolated", flush=True)\nsys.exit(subprocess.run(sys.argv[2:]).returncode)\n' | tee "$work/ours/scripts/run-api-tests-isolated.py" > "$work/clean/scripts/run-api-tests-isolated.py"
gives "$good" "$good"; same_cast() { env PATH="$work/bin:$PATH" RUNNER_TEMP="$work" "$tool" --same-tests chilpa-api "$work/ours" "$work/clean" --lib --test casting; }
expect "the facade's tests in a profile of their own" 0 "isolated" same_cast
gives "$a_fails" "$good" "$good" "$a_fails" 1; expect "a shaky test of the facade, with a build directory set by the caller" 0 "in 1 of 1 without" shared chilpa-api
expect "the facade's tests without our patches build in the clean tree's own too" 0 "" built clean 2 "$work/clean/target"
gives "$good" "$good"; same_cast > /dev/null 2>&1; expect "the options reach cargo" 0 "-p chilpa-api --lib --test casting" cat "$work/ours/asked"

[ "$failures" = 0 ] && echo "drop-in-test: all ok" || { echo "drop-in-test: $failures failed"; exit 1; }
