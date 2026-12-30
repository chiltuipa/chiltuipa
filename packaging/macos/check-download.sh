#!/bin/bash
# Checks a downloaded macOS release file (installer .pkg, .tar.gz archive, or plain binary)
# for signature, notarisation, and Gatekeeper acceptance under com.apple.quarantine.
#   packaging/macos/check-download.sh (--pkg FILE | --tarball FILE | --binary FILE) [--simulate-quarantine] [--dry-run]
#
# Run on a fresh Mac after downloading the release file in a browser, or pass
# --simulate-quarantine to attach com.apple.quarantine before assessing and remove it on exit.
set -euo pipefail

usage() {
    cat <<'EOF' >&2
Usage: check-download.sh (--pkg FILE | --tarball FILE | --binary FILE) [--simulate-quarantine] [--dry-run]
EOF
    exit 2
}

mode=""
target=""
simulate_quarantine=0
dry_run=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --pkg)
            [ "$#" -ge 2 ] || usage
            [ -z "$mode" ] || { echo "check-download.sh: pass only one of --pkg, --tarball, --binary" >&2; exit 2; }
            mode="pkg"
            target=$2
            shift 2
            ;;
        --tarball)
            [ "$#" -ge 2 ] || usage
            [ -z "$mode" ] || { echo "check-download.sh: pass only one of --pkg, --tarball, --binary" >&2; exit 2; }
            mode="tarball"
            target=$2
            shift 2
            ;;
        --binary)
            [ "$#" -ge 2 ] || usage
            [ -z "$mode" ] || { echo "check-download.sh: pass only one of --pkg, --tarball, --binary" >&2; exit 2; }
            mode="binary"
            target=$2
            shift 2
            ;;
        --simulate-quarantine)
            simulate_quarantine=1
            shift
            ;;
        --dry-run)
            dry_run=1
            shift
            ;;
        -h|--help)
            usage
            ;;
        *)
            echo "check-download.sh: unknown option: $1" >&2
            usage
            ;;
    esac
done

[ -n "$mode" ] || { echo "check-download.sh: one of --pkg, --tarball, --binary is required" >&2; exit 2; }
[ -f "$target" ] || { echo "check-download.sh: file not found: $target" >&2; exit 1; }

tmp=""
added_quarantine=""
cleanup() {
    if [ -n "$added_quarantine" ] && [ -e "$added_quarantine" ]; then
        xattr -d com.apple.quarantine "$added_quarantine" 2>/dev/null || true
    fi
    if [ -n "$tmp" ]; then
        rm -rf "$tmp"
    fi
}
trap cleanup EXIT

run_cmd() {
    if [ "$dry_run" = 1 ]; then
        printf 'DRY RUN: %s\n' "$*"
    else
        "$@"
    fi
}

check_quarantine() {
    local path=$1
    if [ "$simulate_quarantine" = 1 ]; then
        run_cmd xattr -w com.apple.quarantine "0081;00000000;Safari;" "$path"
        if [ "$dry_run" != 1 ]; then
            added_quarantine=$path
        fi
    elif [ "$dry_run" != 1 ]; then
        if xattr -p com.apple.quarantine "$path" >/dev/null 2>&1; then
            echo "quarantine attribute is present on $path"
        else
            echo "warning: com.apple.quarantine is not set on $path (use --simulate-quarantine to add it)" >&2
        fi
    fi
}

if [ "$dry_run" != 1 ]; then
    for tool in xattr spctl; do
        command -v "$tool" >/dev/null 2>&1 || {
            echo "check-download.sh: missing tool '$tool' (this script checks downloads on macOS)" >&2
            exit 1
        }
    done
fi

case "$mode" in
    pkg)
        if [ "$dry_run" != 1 ]; then
            for tool in pkgutil xcrun; do
                command -v "$tool" >/dev/null 2>&1 || {
                    echo "check-download.sh: missing tool '$tool'" >&2
                    exit 1
                }
            done
        fi
        check_quarantine "$target"
        run_cmd pkgutil --check-signature "$target"
        run_cmd xcrun stapler validate "$target"
        run_cmd spctl --assess --type install --verbose=4 "$target"
        echo "OK: installer package passed signature, staple, and Gatekeeper checks: $target"
        ;;
    tarball)
        if [ "$dry_run" = 1 ]; then
            if [ "$simulate_quarantine" = 1 ]; then
                run_cmd xattr -w com.apple.quarantine "0081;00000000;Safari;" "<tmpdir>/chiltuipa/chiltuipa"
            else
                run_cmd xattr -p com.apple.quarantine "$target"
                run_cmd xattr -w com.apple.quarantine "<from-archive>" "<tmpdir>/chiltuipa/chiltuipa"
            fi
            run_cmd tar -xzf "$target" -C "<tmpdir>"
            run_cmd codesign --verify --strict --verbose=2 "<tmpdir>/chiltuipa/chiltuipa"
            run_cmd codesign --verify --strict --check-notarization -R='notarized' --verbose=2 "<tmpdir>/chiltuipa/chiltuipa"
            run_cmd spctl --assess --type install --verbose=4 "<tmpdir>/chiltuipa/chiltuipa"
            run_cmd "<tmpdir>/chiltuipa/chiltuipa" --version
            echo "OK: tarball checks printed (dry run): $target"
        else
            command -v codesign >/dev/null 2>&1 || { echo "check-download.sh: missing tool 'codesign'" >&2; exit 1; }
            qval=""
            if [ "$simulate_quarantine" = 1 ]; then
                qval="0081;00000000;Safari;"
            else
                if ! qval=$(xattr -p com.apple.quarantine "$target" 2>/dev/null) || [ -z "$qval" ]; then
                    echo "check-download.sh: com.apple.quarantine is not set on $target (download with a browser or pass --simulate-quarantine)" >&2
                    exit 1
                fi
                echo "quarantine attribute read from archive $target"
            fi
            tmp=$(mktemp -d)
            tar -xzf "$target" -C "$tmp"
            bin="$tmp/chiltuipa/chiltuipa"
            [ -f "$bin" ] || { echo "check-download.sh: chiltuipa/chiltuipa not found inside $target" >&2; exit 1; }
            chmod 755 "$bin"
            # Command-line tar does not propagate com.apple.quarantine; copy it onto the unpacked binary.
            run_cmd xattr -w com.apple.quarantine "$qval" "$bin"
            added_quarantine=$bin
            run_cmd codesign --verify --strict --verbose=2 "$bin"
            run_cmd codesign --verify --strict --check-notarization -R='notarized' --verbose=2 "$bin"
            run_cmd spctl --assess --type install --verbose=4 "$bin"
            "$bin" --version
            echo "OK: tarball binary passed signature, notarisation, Gatekeeper, and start checks: $target"
        fi
        ;;
    binary)
        if [ "$dry_run" != 1 ]; then
            command -v codesign >/dev/null 2>&1 || { echo "check-download.sh: missing tool 'codesign'" >&2; exit 1; }
        fi
        check_quarantine "$target"
        run_cmd codesign --verify --strict --verbose=2 "$target"
        run_cmd codesign --verify --strict --check-notarization -R='notarized' --verbose=2 "$target"
        run_cmd spctl --assess --type install --verbose=4 "$target"
        if [ "$dry_run" = 1 ]; then
            run_cmd "$target" --version
            echo "OK: binary checks printed (dry run): $target"
        else
            "$target" --version
            echo "OK: binary passed signature, notarisation, Gatekeeper, and start checks: $target"
        fi
        ;;
esac
