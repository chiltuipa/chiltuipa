#!/bin/bash
# Screen reader bench. Opt in: not part of cargo test.
#   tools/tests/screen_reader/run.sh            builds the image if missing, runs everything, prints the report path
# Needs podman (rootless is enough). The container has no network.
# Environment: CHILTUIPA_BIN  path of a chiltuipa binary built for Fedora 45 (default: cargo build in the builder image)
#              CHILTUIPA_LIBRARY_BIN  the program that writes the test music, built the same way (default: examples/library beside CHILTUIPA_BIN)
#              BENCH_ART      art mode the program starts with (default off; "auto" shows the cover mosaic)
#              BENCH_READER  auto (default), on or off: "off" shows that the checks fail without the mode
#              BENCH_CMD     another program in the terminal, such as "sleep 9999": every check of a spoken word must fail
#              BENCH_SOURCES=1  also the scenario "Sources in a search" (sources.sh), "only": that alone; the container then may make namespaces
#              BENCH_SCENARIOS  the file of scenarios to run (default scenarios.sh); music in the background: BENCH_CMD="bash --norc" BENCH_SCENARIOS=scenarios_background.sh
#              BENCH_PIPEWIRE=1  PipeWire with a null sink "bench" inside the container (scenario B4 of scenarios_background.sh)
#              BENCH_KEEP=1   leave the container running for debugging
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
out=${BENCH_OUT:-$root/target/screen-reader}
mkdir -p "$out"
# The tag follows the Containerfile, so a host with an older image builds (or is sent) the new one.
image=chiltuipa-srbench:$(sha256sum "$here/Containerfile" | cut -c1-10)
podman image exists "$image" || podman build -q -t "$image" -f "$here/Containerfile" "$here"
bin=${CHILTUIPA_BIN:-}
if [ -z "$bin" ]; then
  podman image exists chiltuipa-builder || podman build -q -t chiltuipa-builder -f "$root/packaging/containers/ci.Containerfile" "$root/packaging/containers"
  mkdir -p "$out/cargo"
  podman run --rm -v "$root:/src:z" -v "$out/cargo:/target:z" -e CARGO_TARGET_DIR=/target -w /src chiltuipa-builder \
    cargo build --locked -p chiltuipa --bin chiltuipa --example library
  bin=$out/cargo/debug/chiltuipa
  lib=$out/cargo/debug/examples/library
else
  lib=${CHILTUIPA_LIBRARY_BIN:-$(dirname "$bin")/examples/library}
fi
rm -rf "$out/music" "$out/many" "$out/styles"
# The program that writes the test music is built for Fedora 45 like chiltuipa itself, so it runs in the bench's image and
# not on the host, whose libraries may be other ones.
podman run --rm --network=none -v "$lib:/opt/library:ro,z" -v "$out:/out:z" "$image" \
  sh -c '/opt/library /out/music && /opt/library /out/many 40 && /opt/library /out/styles styles' || { echo "report: none (the test music could not be made)" >&2; exit 2; }
name=srbench-$$
cleanup() { [ -n "${BENCH_KEEP:-}" ] || podman rm -f "$name" >/dev/null 2>&1 || true; }
trap cleanup EXIT
# The scenario "Sources in a search" needs source plugins, and those run in Chilpa's sandbox, which makes namespaces of
# its own: only then does the container get these rights. It runs as a
# plain user there, because Chilpa starts no plugin as root. It has no network either way.
sandbox=()
[ -z "${BENCH_SOURCES:-}" ] || sandbox=(--security-opt label=disable --security-opt seccomp=unconfined --security-opt unmask=ALL -e BENCH_SOURCES=1
  --user 1000:1000 --tmpfs /run/bench:rw,exec,mode=1777)
podman run -d --name "$name" "${sandbox[@]}" --cpus=2 --memory=4g --network=none -e BENCH_ART="${BENCH_ART:-off}" ${BENCH_PIPEWIRE:+-e BENCH_PIPEWIRE=1} ${BENCH_OUTPUT:+-e BENCH_OUTPUT="$BENCH_OUTPUT"} ${BENCH_SINK_OFF:+-e BENCH_SINK_OFF="$BENCH_SINK_OFF"} -e CHILTUIPA_SCREEN_READER="${BENCH_READER:-}" ${BENCH_CMD:+-e BENCH_CMD="$BENCH_CMD"} \
  -v "$here:/bench:ro,z" -v "$bin:/opt/chiltuipa:ro,z" -v "$out/music:/music:ro,z" -v "$out/many:/many:ro,z" -v "$out/styles:/styles:ro,z" \
  "$image" dbus-run-session -- /bench/session.sh >/dev/null
stop() { echo "bench stack broken: $1" >&2; echo "report: none ($1)"; exit 2; }
ready=
for _ in $(seq 120); do podman exec "$name" test -f /run/bench/ready 2>/dev/null && { ready=1; break; }; sleep 1; done
[ -n "$ready" ] || stop "the session did not become ready in 120 seconds"
sleep 8
# Before the first check: a dead stack (no Orca, no speech dispatcher, no log) must fail by name, not by the texts of checks.
podman exec "$name" bash -c 'pgrep -f "[o]rca --replace" >/dev/null' || stop "Orca is not running"
podman exec "$name" bash -c 'pgrep -f "[s]peech-dispatch" >/dev/null' || stop "speech-dispatcher is not running"
podman exec "$name" bash -c 'pid=$(cat /run/bench/module.pid 2>/dev/null); [ -n "$pid" ] && kill -0 "$pid"' || stop "the module that writes the speech log is not running"
podman exec "$name" test -e /run/bench/speech.log || stop "the speech log does not exist"
rc=0
[ "${BENCH_SOURCES:-}" = only ] || podman exec "$name" bash "/bench/${BENCH_SCENARIOS:-scenarios.sh}" || rc=$?
if [ -n "${BENCH_SOURCES:-}" ]; then
  podman exec "$name" bash /bench/sources.sh || rc=$?
else
  echo "not run: the scenario \"Sources in a search\" (BENCH_SOURCES=1)"
fi
podman cp "$name:/run/bench/results/report.md" "$out/report.md" 2>/dev/null || true
podman cp "$name:/run/bench/speech.log" "$out/speech.log" 2>/dev/null || true
echo "report: $out/report.md"
exit $rc
