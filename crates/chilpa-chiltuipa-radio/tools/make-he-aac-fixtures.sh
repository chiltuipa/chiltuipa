#!/bin/sh
# Generates the synthetic HE-AAC v1, HE-AAC v2, and plain AAC-LC fixtures kept in
# tests/fixtures/ (used by unit, relay, HLS, and Chilpa end-to-end tests).
# Encoding HE-AAC requires an ffmpeg build with full libfdk_aac (AOT 5 and 29).
set -eu

DIR=$(cd "$(dirname "$0")/../tests/fixtures" && pwd)
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

ffmpeg -y -v error \
  -f lavfi -i "aevalsrc='0.25*sin(2*PI*440*t)+0.20*sin(2*PI*2000*t)+0.15*sin(2*PI*8000*t)+0.12*sin(2*PI*12000*t)+0.10*sin(2*PI*15000*t)|0.25*sin(2*PI*440*t)+0.20*sin(2*PI*2000*t)+0.15*sin(2*PI*8000*t)+0.12*sin(2*PI*12000*t)+0.10*sin(2*PI*15000*t)':s=48000:d=4" \
  "$TMP/tones48.wav"

ffmpeg -y -v error \
  -f lavfi -i "aevalsrc='0.25*sin(2*PI*440*t)+0.20*sin(2*PI*2000*t)+0.15*sin(2*PI*8000*t)+0.12*sin(2*PI*12000*t)+0.10*sin(2*PI*15000*t)|0.25*sin(2*PI*440*t)+0.20*sin(2*PI*2000*t)+0.15*sin(2*PI*8000*t)+0.12*sin(2*PI*12000*t)+0.10*sin(2*PI*15000*t)':s=44100:d=4" \
  "$TMP/tones44.wav"

ffmpeg -y -v error \
  -f lavfi -i "aevalsrc='0.4*sin(2*PI*(200+2225*t)*t)|0.4*sin(2*PI*(200+2225*t)*t)':s=48000:d=4" \
  "$TMP/sweep48.wav"

ffmpeg -y -v error \
  -f lavfi -i "aevalsrc='0.35*sin(2*PI*440*t)+0.25*sin(2*PI*10000*t)|0.35*sin(2*PI*1320*t)+0.25*sin(2*PI*14000*t)':s=48000:d=4" \
  "$TMP/lr48.wav"

ffmpeg -y -v error -i "$TMP/tones44.wav" -t 2 -c:a aac -profile:a aac_low -b:a 128k -f adts "$DIR/lc_44k.aac"

if ffmpeg -v error -h encoder=libfdk_aac 2>/dev/null | grep -q "aac_he_v2"; then
  ffmpeg -y -v error -i "$TMP/tones48.wav" -c:a libfdk_aac -profile:a aac_he -b:a 64k -f adts "$DIR/tones_hev1.aac"
  ffmpeg -y -v error -i "$TMP/tones48.wav" -c:a libfdk_aac -profile:a aac_he_v2 -b:a 48k -f adts "$DIR/tones_hev2.aac"
  ffmpeg -y -v error -i "$TMP/sweep48.wav" -c:a libfdk_aac -profile:a aac_he -b:a 64k -f adts "$DIR/sweep_hev1.aac"
  ffmpeg -y -v error -i "$TMP/lr48.wav" -c:a libfdk_aac -profile:a aac_he_v2 -b:a 48k -f adts "$DIR/lr_hev2.aac"
  ffmpeg -y -v error -i "$TMP/tones44.wav" -c:a libfdk_aac -profile:a aac_he -b:a 64k -f adts "$DIR/tones44_hev1.aac"
else
  echo "note: this ffmpeg build lacks full HE-AAC libfdk_aac encoding; keeping existing HE-AAC fixtures" >&2
fi
