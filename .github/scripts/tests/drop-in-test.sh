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

# The pretend cargo prints the file "output" of the directory it runs in, and fails when that says so. The second
# time there it prints "again" instead, when there is one. It writes down what it was asked.
mkdir -p "$work/bin" "$work/ours" "$work/clean"
cat > "$work/bin/cargo" <<'EOF'
#!/bin/bash
echo "$*" >> asked
said=output; [ "$(wc -l < asked)" -gt 1 ] && [ -f again ] && said=again
cat "$said"
! grep -qE "FAILED|^error" "$said"
EOF
chmod +x "$work/bin/cargo"
same() { env PATH="$work/bin:$PATH" RUNNER_TEMP="$work" GITHUB_ACTIONS=true "$tool" --same-tests chilpa-cast "$work/ours" "$work/clean"; }
good=$'test a ... ok\ntest b ... ok\ntest result: ok. 2 passed'
a_fails=$'test a ... FAILED\ntest b ... ok\ntest result: FAILED. 1 passed; 1 failed'
both_fail=$'test a ... FAILED\ntest b ... FAILED\ntest result: FAILED. 0 passed; 2 failed'
gives() { # with-our-patches without-them [with-our-patches-the-second-time]
    rm -f "$work"/*/asked "$work/ours/again"
    echo "$1" > "$work/ours/output"; echo "$2" > "$work/clean/output"
    [ $# -lt 3 ] || echo "$3" > "$work/ours/again"
}
gives "$good" "error: not to be run"; expect "all tests pass" 0 "test b ... ok" same
gives "$a_fails" "$good"; expect "a test fails only with our patches" 1 "::error title=drop-in::tests of chilpa-cast that fail only with our patches:%0Aa%0A" same
gives "$a_fails" "$good" "$good"; expect "a test fails with our patches only once" 1 "::error title=drop-in::tests of chilpa-cast that failed once with our patches and then passed" same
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
expect "the options reach cargo" 0 "-p chilpa-api --lib --test casting" cat "$work/ours/asked"

# What our crates add to the files of Chilpa they share has its own tests.
expect "the join of the shared files passes its own tests" 0 "" "$(dirname "$0")/join-test.sh"

[ "$failures" = 0 ] && echo "drop-in-test: all ok" || { echo "drop-in-test: $failures failed"; exit 1; }
