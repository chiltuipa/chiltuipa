#!/bin/sh
# Renders the PNG sizes in icons/ from io.github.chiltuipa.Chiltuipa.svg (needs ImageMagick).
# Run it after every change of the SVG and commit the result.
set -eu
d=$(cd "$(dirname "$0")" && pwd)
for s in 16 32 48 64 128 256; do
  magick -background none -density $((s * 96 * 4 / 128)) "$d/io.github.chiltuipa.Chiltuipa.svg" -resize "${s}x${s}" "$d/icons/$s.png"
done
