#!/bin/bash
# Checks a macOS package BOM produced by `pkgutil --expand-full`.
#   packaging/macos/check-bom.sh BOM_FILE
#
# Verifies that lsbom succeeds with at least one entry, that every directory and
# ./bin/chiltuipa have mode ending in 0755, and that the binary and third-party
# licenses file are present.
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
    echo "Usage: check-bom.sh BOM_FILE" >&2
    exit 2
fi

bom=$1
if [ ! -f "$bom" ]; then
    echo "check-bom.sh: BOM file not found: $bom" >&2
    exit 1
fi

lsbom -p mf "$bom" | awk -F'\t' '
{
    lines++
    mode = $1
    path = $2
    if (mode ~ /^0?4[0-7]{4}$/ && mode !~ /0755$/) {
        print "check-bom.sh: bad directory mode: " mode "\t" path > "/dev/stderr"
        bad = 1
    }
    if (path == "./bin/chiltuipa") {
        seen_bin = 1
        if (mode !~ /0755$/) {
            print "check-bom.sh: bad binary mode: " mode "\t" path > "/dev/stderr"
            bad = 1
        }
    }
    if (path == "./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt") {
        seen_licenses = 1
    }
}
END {
    if (lines == 0) {
        print "check-bom.sh: lsbom produced no output" > "/dev/stderr"
        exit 1
    }
    if (!seen_bin) {
        print "check-bom.sh: missing ./bin/chiltuipa" > "/dev/stderr"
        exit 1
    }
    if (!seen_licenses) {
        print "check-bom.sh: missing ./share/doc/chiltuipa/licenses/THIRD-PARTY-LICENSES.txt" > "/dev/stderr"
        exit 1
    }
    exit bad
}
'
