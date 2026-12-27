#!/bin/sh
# Makes the picture tests/scaling.rs compares with, from detail.png (rings
# that get finer outwards and a block of thin lines, kept in the repository).
set -e
cd "$(dirname "$0")/../tests/fixtures"
magick detail.png -colorspace RGB -filter Lanczos -resize '80x80!' -colorspace sRGB -depth 8 -strip reference.png
