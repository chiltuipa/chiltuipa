#!/bin/bash
# Builds a macOS installer package (.pkg) from a staged directory holding chiltuipa.
#   packaging/macos/build-pkg.sh --src DIR --version VER --out FILE [--identifier ID] [--sign IDENTITY] [--dry-run]
#
# Installs chiltuipa to /usr/local/bin/chiltuipa (mode 0755) and optional LICENSE and
# licenses/ to /usr/local/share/doc/chiltuipa/ (dirs 0755, files 0644). Uses pkgbuild
# to build the component package and productbuild to wrap it as a distribution package
# that can be signed with a Developer ID Installer certificate, notarised, and stapled
# for offline installs.
set -euo pipefail

usage() {
    cat <<'EOF' >&2
Usage: build-pkg.sh --src DIR --version VER --out FILE [--identifier ID] [--sign IDENTITY] [--dry-run]
EOF
    exit 2
}

src=""
version=""
out=""
identifier="io.github.chiltuipa.chiltuipa.pkg"
sign_identity="${MACOS_INSTALLER_SIGN_IDENTITY:-}"
dry_run=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --src)
            [ "$#" -ge 2 ] || usage
            src=$2
            shift 2
            ;;
        --version)
            [ "$#" -ge 2 ] || usage
            version=$2
            shift 2
            ;;
        --out)
            [ "$#" -ge 2 ] || usage
            out=$2
            shift 2
            ;;
        --identifier)
            [ "$#" -ge 2 ] || usage
            identifier=$2
            shift 2
            ;;
        --sign)
            [ "$#" -ge 2 ] || usage
            sign_identity=$2
            shift 2
            ;;
        --dry-run)
            dry_run=1
            shift
            ;;
        -h|--help)
            usage
            ;;
        *)
            echo "build-pkg.sh: unknown option: $1" >&2
            usage
            ;;
    esac
done

[ -n "$src" ] || { echo "build-pkg.sh: --src is required" >&2; exit 2; }
[ -n "$version" ] || { echo "build-pkg.sh: --version is required" >&2; exit 2; }
[ -n "$out" ] || { echo "build-pkg.sh: --out is required" >&2; exit 2; }

if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([.~-][A-Za-z0-9.]+)?$ ]]; then
    echo "build-pkg.sh: invalid version '$version'" >&2
    exit 2
fi
if ! [[ $identifier =~ ^[A-Za-z0-9.-]+$ ]]; then
    echo "build-pkg.sh: invalid identifier '$identifier'" >&2
    exit 2
fi
if [ ! -d "$src" ]; then
    echo "build-pkg.sh: source directory does not exist: $src" >&2
    exit 1
fi
if [ ! -f "$src/chiltuipa" ] || [ -L "$src/chiltuipa" ]; then
    echo "build-pkg.sh: regular file not found: $src/chiltuipa" >&2
    exit 1
fi
if [ -n "$sign_identity" ] && [ ! -s "$src/licenses/THIRD-PARTY-LICENSES.txt" ]; then
    echo "build-pkg.sh: signed package requires non-empty $src/licenses/THIRD-PARTY-LICENSES.txt" >&2
    exit 1
fi

umask 022
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

root="$tmp/root"
mkdir -p "$root/bin"
install -m 0755 "$src/chiltuipa" "$root/bin/chiltuipa"

docdir="$root/share/doc/chiltuipa"
if [ -f "$src/LICENSE" ] && [ ! -L "$src/LICENSE" ]; then
    mkdir -p "$docdir"
    install -m 0644 "$src/LICENSE" "$docdir/LICENSE"
fi
if [ -d "$src/licenses" ] && [ ! -L "$src/licenses" ]; then
    mkdir -p "$docdir/licenses"
    cp -R "$src/licenses/." "$docdir/licenses/"
    find "$docdir/licenses" -type d -exec chmod 0755 {} +
    find "$docdir/licenses" -type f -exec chmod 0644 {} +
fi
if [ -d "$src/models" ] && [ ! -L "$src/models" ]; then
    modelsdir="$root/share/chiltuipa/models"
    mkdir -p "$modelsdir"
    cp -R "$src/models/." "$modelsdir/"
    find "$modelsdir" -type d -exec chmod 0755 {} +
    find "$modelsdir" -type f -exec chmod 0644 {} +
fi
# Ensure every staged directory is world-traversable even under a restrictive caller umask.
find "$root" -type d -exec chmod 0755 {} +

component="$tmp/chiltuipa-component.pkg"
pkgbuild_cmd=(
    pkgbuild
    --root "$root"
    --identifier "$identifier"
    --version "$version"
    --install-location /usr/local
    "$component"
)
productbuild_cmd=(productbuild --package "$component")
if [ -n "$sign_identity" ]; then
    productbuild_cmd+=(--sign "$sign_identity" --timestamp)
fi
productbuild_cmd+=("$out")

if [ "$dry_run" = 1 ]; then
    echo "DRY RUN: staged payload under /usr/local:"
    (
        cd "$root"
        find . -mindepth 1 | sort | while IFS= read -r p; do
            mode=$(stat -c '%a' "$p" 2>/dev/null || stat -f '%Lp' "$p")
            printf '%s %s\n' "$mode" "$p"
        done
    )
    printf 'DRY RUN: %s\n' "${pkgbuild_cmd[*]}"
    printf 'DRY RUN: %s\n' "${productbuild_cmd[*]}"
    exit 0
fi

for tool in pkgbuild productbuild; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "build-pkg.sh: missing tool '$tool' (this script builds packages on macOS)" >&2
        exit 1
    }
done

mkdir -p "$(dirname "$out")"
"${pkgbuild_cmd[@]}"
"${productbuild_cmd[@]}"
echo "build-pkg.sh: wrote $out"
