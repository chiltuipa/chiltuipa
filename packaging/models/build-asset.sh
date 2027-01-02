#!/bin/bash
# Build the reproducible DJ models release asset tarball from verified files.
# Does NOT publish or upload anything.
#
# Usage:
#   packaging/models/build-asset.sh (--dir DIR | --from-upstream) --out DIR [OPTIONS]
#
# Options:
#   --manifest PATH      Path to models.toml (default: packaging/models.toml).
#   --profile NAME       default (default), small, or all.
#   --dir DIR            Directory containing already-fetched/converted model files.
#   --from-upstream      Fetch and convert from upstream sources first (needs network).
#   --out DIR            Output directory for the tarball and .sha256 file.
#   --converter-dir DIR  Directory with converter scripts (for --from-upstream).
#   --msst DIR           Music-Source-Separation-Training checkout (for scformer-int8).
set -euo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
repo_root=$(cd "$script_dir/../.." && pwd)
fetch="$script_dir/fetch-models.sh"

manifest="$repo_root/packaging/models.toml"
profile="default"
in_dir=""
from_upstream=0
out_dir=""
converter_dir="$repo_root/scripts"
msst_dir=""

usage() {
    sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --manifest)      [ "$#" -ge 2 ] || usage; manifest=$2; shift 2 ;;
        --profile)       [ "$#" -ge 2 ] || usage; profile=$2; shift 2 ;;
        --dir)           [ "$#" -ge 2 ] || usage; in_dir=$2; shift 2 ;;
        --from-upstream) from_upstream=1; shift ;;
        --out)           [ "$#" -ge 2 ] || usage; out_dir=$2; shift 2 ;;
        --converter-dir) [ "$#" -ge 2 ] || usage; converter_dir=$2; shift 2 ;;
        --msst)          [ "$#" -ge 2 ] || usage; msst_dir=$2; shift 2 ;;
        -h|--help)       usage ;;
        *) echo "build-asset.sh: unknown option: $1" >&2; usage ;;
    esac
done

[ -n "$out_dir" ] || { echo "build-asset.sh: --out DIR is required" >&2; exit 2; }
if [ -n "$in_dir" ] && [ "$from_upstream" -eq 1 ]; then
    echo "build-asset.sh: pass either --dir or --from-upstream, not both" >&2
    exit 2
fi
if [ -z "$in_dir" ] && [ "$from_upstream" -eq 0 ]; then
    echo "build-asset.sh: pass either --dir or --from-upstream" >&2
    exit 2
fi

asset_name=$(awk '
    /^\[/ { in_asset = ($0 == "[asset]"); next }
    in_asset && /^[[:space:]]*name[[:space:]]*=/ {
        sub(/^[^=]*=[[:space:]]*/, "")
        gsub(/^[[:space:]]*"|"[[:space:]]*$/, "")
        print; exit
    }
' "$manifest")
[ -n "$asset_name" ] || { echo "build-asset.sh: [asset].name missing in $manifest" >&2; exit 1; }

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$@"
    else
        shasum -a 256 "$@"
    fi
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
stage="$tmp/asset"
mkdir -p "$stage/models" "$stage/licenses"

# Strict release verification: refuses missing, pending-conversion, truncated, or wrong-checksum files.
if [ "$from_upstream" -eq 1 ]; then
    extra=()
    [ -n "$msst_dir" ] && extra+=(--msst "$msst_dir")
    bash "$fetch" --manifest "$manifest" --profile "$profile" --from-upstream \
        --out "$stage/models" --copy-licences "$stage/licenses" \
        --converter-dir "$converter_dir" --release "${extra[@]}"
else
    bash "$fetch" --manifest "$manifest" --profile "$profile" --from-asset "$in_dir" \
        --out "$stage/models" --copy-licences "$stage/licenses" --release
fi

# Build deterministic MANIFEST.txt and SHA256SUMS.
{
    printf 'profile=%s\n' "$profile"
    bash "$fetch" --manifest "$manifest" --profile "$profile" --list
} > "$stage/MANIFEST.txt"
chmod 0644 "$stage/MANIFEST.txt"

(
    cd "$stage"
    LC_ALL=C find models licenses -type f | LC_ALL=C sort | while IFS= read -r f; do
        sha256_file "$f"
    done > SHA256SUMS
    chmod 0644 SHA256SUMS
)

mkdir -p "$out_dir"
# The archive is written from another folder.
out_dir=$(cd "$out_dir" && pwd)
out_tar="$out_dir/$asset_name"
out_sum="$out_dir/${asset_name}.sha256"

if tar --version 2>/dev/null | grep -q 'GNU tar'; then
    (
        cd "$stage"
        tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='UTC 1970-01-01' -cf - MANIFEST.txt SHA256SUMS models licenses | gzip -n > "$out_tar"
    )
else
    (
        cd "$stage"
        files=$(LC_ALL=C find MANIFEST.txt SHA256SUMS models licenses -type f | LC_ALL=C sort)
        # shellcheck disable=SC2086
        tar -cf - $files | gzip -n > "$out_tar"
    )
fi

(cd "$out_dir" && sha256_file "$asset_name" > "$out_sum")
echo "build-asset.sh: wrote $out_tar"
cat "$out_sum"
echo "build-asset.sh: nothing was published. Upload both files as release assets when ready."
