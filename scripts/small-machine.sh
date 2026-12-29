#!/bin/bash
# Measure the built release `chiltuipa` binary inside a resource-capped container
# on a 100,000-song synthetic library and a pretend Subsonic server (or Navidrome).
#
#   scripts/small-machine.sh [-b BIN] [-p PROBE] [-d DIR] [-i IMAGE] [-t SECONDS] [-n TRACKS] [--generous]
#
# Default rounds (no swap: --memory-swap equals --memory):
#   1. 0.25 CPU, 512 MiB RAM, no swap
#   2. 1 CPU, 1 GiB RAM, no swap
# With --generous (for fast manual smoke runs): 2 CPUs, 4 GiB RAM, no swap.
set -euo pipefail

BIN=
PROBE=
DIR=${SMALL_MACHINE_DIR:-}
CLEAN_DIR=0
IMAGE=${SMALL_MACHINE_IMAGE:-}
SECONDS_PER_ROUND=${SMALL_MACHINE_SECONDS:-300}
[ -n "$SECONDS_PER_ROUND" ] || SECONDS_PER_ROUND=300
TRACKS=${SMALL_MACHINE_TRACKS:-100000}
PORT=${SMALL_MACHINE_PORT:-18453}
GENEROUS=0

while [ $# -gt 0 ]; do
    case "$1" in
        -b) BIN=$2; shift 2 ;;
        -p) PROBE=$2; shift 2 ;;
        -d) DIR=$2; shift 2 ;;
        -i) IMAGE=$2; shift 2 ;;
        -t) SECONDS_PER_ROUND=$2; shift 2 ;;
        -n) TRACKS=$2; shift 2 ;;
        --generous) GENEROUS=1; shift ;;
        -h|--help)
            sed -n '2,12p' "$0"
            exit 0
            ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

if [ -z "$DIR" ]; then
    DIR=$(mktemp -d "${TMPDIR:-/tmp}/chiltuipa-small-machine.XXXXXX")
    CLEAN_DIR=1
fi
trap 'if [ "$CLEAN_DIR" = 1 ]; then rm -rf "$DIR"; fi' EXIT

target_root=${CARGO_TARGET_DIR:-target}
[ -n "$BIN" ] || BIN="$target_root/release/chiltuipa"
[ -x "$BIN" ] || { echo "release binary not found at $BIN (build with: cargo build --locked --release -p chiltuipa --example small_machine_probe)" >&2; exit 2; }
BIN=$(readlink -f "$BIN")

[ -n "$PROBE" ] || PROBE="$(dirname "$BIN")/examples/small_machine_probe"
[ -x "$PROBE" ] || { echo "probe binary not found at $PROBE (build with: cargo build --locked --release -p chiltuipa --example small_machine_probe)" >&2; exit 2; }
PROBE=$(readlink -f "$PROBE")

RUNTIME=${SMALL_MACHINE_RUNTIME:-}
if [ -z "$RUNTIME" ]; then
    if command -v podman >/dev/null 2>&1; then
        RUNTIME=podman
    elif command -v docker >/dev/null 2>&1; then
        RUNTIME=docker
    else
        echo "podman or docker is needed" >&2
        exit 2
    fi
fi

if [ -z "$IMAGE" ]; then
    if "$RUNTIME" image exists localhost/chiltuipa-builder:latest 2>/dev/null; then
        IMAGE=localhost/chiltuipa-builder:latest
    else
        IMAGE=docker.io/library/ubuntu:24.04
    fi
fi

mkdir -p "$DIR/bin"
DIR=$(cd "$DIR" && pwd)
cp -f "$BIN" "$DIR/bin/chiltuipa"
cp -f "$PROBE" "$DIR/bin/small_machine_probe"
chmod +x "$DIR/bin/chiltuipa" "$DIR/bin/small_machine_probe"

Z=
if [ "$RUNTIME" = podman ]; then
    Z=",z"
fi

# Prepare the 100,000-track synthetic library + profile once inside the container image
# (so library paths match `/fixture` inside every measurement round).
"$RUNTIME" run --rm \
    --security-opt no-new-privileges \
    -v "$DIR/bin":/opt/ct:ro${Z} \
    -v "$DIR":/work:rw${Z} \
    "$IMAGE" \
    /opt/ct/small_machine_probe --prep /work/fixture "$TRACKS" "$PORT"

run_round() {
    local label=$1 cpus=$2 mem=$3
    local round_work="$DIR/round-${label//[^a-zA-Z0-9_-]/_}"
    rm -rf "$round_work"
    mkdir -p "$round_work"
    "$RUNTIME" run --rm \
        --security-opt no-new-privileges \
        --cpus="$cpus" \
        --memory="$mem" \
        --memory-swap="$mem" \
        --pids-limit=512 \
        -v "$DIR/bin":/opt/ct:ro${Z} \
        -v "$DIR/fixture":/work/fixture:ro${Z} \
        -v "$round_work":/round:rw${Z} \
        "$IMAGE" \
        /opt/ct/small_machine_probe --run /opt/ct/chiltuipa /work/fixture/profile /round "$PORT" "$SECONDS_PER_ROUND" "$label"
}

echo "| Round | First screen | Key to frame (median / worst) | Peak memory (memory.peak) | CPU in first 5 min | CPU while playing | Threads | Killed for memory |"
echo "| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |"
if [ "$GENEROUS" = 1 ]; then
    run_round "generous-2cpu-4g" "2" "4g"
else
    run_round "0.25cpu-512m" "0.25" "512m"
    run_round "1cpu-1g" "1" "1g"
fi
