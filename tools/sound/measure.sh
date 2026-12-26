#!/bin/bash
# Measures what chiltuipa's sound path calculates, with audioproof, and compares it with the
# stored limits in tools/sound/limits/. No sound card: the engine plays to its file output
# through the example `sound_device` (crates/chiltuipa/examples/sound_device.rs).
#
#   measure.sh pr     DSD64 to PCM (audioproof quick, class A, one realisation of the signals)
#                     and the volume at 50 % and 23 %
#   measure.sh full   the same with 8 realisations of the signals, and the volume at 10 % too
#
# Environment: AUDIOPROOF (the program, default: audioproof), SOUND_DEVICE (default:
# target/debug/examples/sound_device), OUT (default: a new folder in the temporary place).
# SOUND_DEVICE_FAULT=bits16|level plants a fault, to see that this turns red.
#
# DSD to PCM is judged by `audioproof gate`: the figures of the new run against the stored
# result, each with the repeatability audioproof recorded in it. The volume is judged by the
# plain comparison below, because `gate` takes results of the classes A to C and the volume is
# measured by `pcm-stage` (class E), which judges nothing itself.
set -uo pipefail
mode=${1:-pr}
here=$(cd "$(dirname "$0")" && pwd)
ap=${AUDIOPROOF:-audioproof}
sd=$(realpath "${SOUND_DEVICE:-target/debug/examples/sound_device}")
out=${OUT:-$(mktemp -d)}
mkdir -p "$out"
failed=0
skipped=""
case $mode in
  pr) repeat=() percents="50 23" ;;
  full) repeat=(--repeat 8) percents="50 23 10" ;;
  *) echo "usage: measure.sh pr|full" >&2; exit 2 ;;
esac
echo "audioproof: $("$ap" --version)"

echo "== DSD64 to PCM =="
if "$ap" quick sdev --class A --command "$sd dsd {input} {output}" "${repeat[@]}" --out "$out/dsd" >"$out/dsd.log" 2>&1; then
  jq 'del(.plots)' "$out/dsd/results.json" >"$out/dsd.json"
  "$ap" gate "$here/limits/dsd64.json" "$out/dsd.json" || failed=1
else
  tail -5 "$out/dsd.log"; echo "DSD to PCM could not be measured"; failed=1
fi

echo "== volume =="
if ! "$ap" pcm-stage --help >/dev/null 2>&1; then
  skipped="volume"
  echo "SKIPPED: volume ($("$ap" --version) has no pcm-stage)"
  echo "(pcm-stage comes with audioproof 0.3.0; change tools/sound/pin.env)"
else
  lim=$here/limits/volume.json
  for p in $percents; do
    if ! "$ap" pcm-stage --command "$sd volume $p {input} {output}" --rates 44100 96000 -o "$out/volume-$p.json" >"$out/volume-$p.log" 2>&1; then
      tail -5 "$out/volume-$p.log"; echo "volume $p % could not be measured"; failed=1; continue
    fi
    # One line for each rate: the gain against the curve (volume = percent^3), the noise next to
    # a -60 dBFS tone, all harmonics of a -1 dBFS tone together, the delay, and whether the
    # level steps stay within the tool's own 0.1 dB.
    jq -r --argjson l "$(jq -c . "$lim")" --argjson p "$p" '
      .rates[] | . as $r | ($l.percent[($p|tostring)][($r.rate_hz|tostring)]) as $m
      | ((.gain.gain_db - (60 * (($p / 100) | log10))) | fabs) as $gain_error
      | .noise.next_to_tone.level_dbfs as $noise
      | ([.harmonics[] | select(.input_dbfs == -1) | .sum.level_dbfs][0]) as $harm
      | (.linearity.falls_behind_above_dbfs == null and .linearity.falls_behind_below_dbfs == null) as $linear
      | ($gain_error <= $l.gain_error_db and $noise <= $m.noise_dbfs and $harm <= $m.harmonics_dbfs and .delay.samples == 0 and $linear) as $ok
      | "\(if $ok then "ok  " else "FAIL" end) \($p) % at \($r.rate_hz) Hz: gain error \($gain_error * 1000 | round / 1000) dB (limit \($l.gain_error_db)), noise \($noise * 10 | round / 10) dBFS (limit \($m.noise_dbfs)), harmonics \($harm * 10 | round / 10) dBFS (limit \($m.harmonics_dbfs)), delay \(.delay.samples) samples, steps within 0.1 dB: \($linear)"
    ' "$out/volume-$p.json" | tee "$out/volume-$p.txt"
    grep -q '^FAIL' "$out/volume-$p.txt" && failed=1
    [ "$(jq '.errors | length' "$out/volume-$p.json")" = 0 ] || { echo "volume $p %: audioproof reported errors"; failed=1; }
  done
fi
if [ $failed != 0 ]; then echo "sound: OUTSIDE the stored limits or not measurable"
elif [ -n "$skipped" ]; then echo "DSD64 to PCM within the stored limits; volume SKIPPED"
else echo "DSD64 to PCM and volume within the stored limits"; fi
exit $failed
