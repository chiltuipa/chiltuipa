#!/bin/bash
# Fetch, convert, verify, and stage the DJ models declared in packaging/models.toml.
#
# Usage:
#   packaging/models/fetch-models.sh [OPTIONS]
#
# Modes (pick one):
#   --verify-dir DIR       Verify selected models already in DIR.
#   --from-asset PATH      Unpack/copy selected models from a release asset .tar.gz or directory into --out.
#   --from-upstream        Download from upstream source URLs, verify source sums, convert where needed, into --out.
#   --list                 Print selected manifest entries (tab-separated).
#
# Options:
#   --manifest PATH        Path to models.toml (default: packaging/models.toml).
#   --profile NAME         default (beats, voices, separator), small (beats, voices, separator-small), or all.
#   --out DIR              Destination directory for staged models (required for --from-asset / --from-upstream).
#   --copy-licences DIR    Copy model licence texts and README into DIR.
#   --converter-dir DIR    Directory containing convert-spleeter.py / convert-scformer.py (default: scripts).
#   --msst DIR             ZFTurbo/Music-Source-Separation-Training checkout (for scformer-int8 conversion).
#   --allow-missing        CI mode: emit NOTICE and exit 0 when an asset or model is missing or pending-conversion.
#                          A file that IS present with the wrong size or checksum still fails.
#   --release              Strict mode (default): fail on missing, unreadable, pending-conversion, truncated, or bad files.
set -euo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
repo_root=$(cd "$script_dir/../.." && pwd)

manifest="$repo_root/packaging/models.toml"
profile="default"
mode=""
from_asset=""
verify_dir=""
out_dir=""
copy_licences=""
converter_dir="$repo_root/scripts"
msst_dir=""
allow_missing=0

usage() {
    sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --manifest)      [ "$#" -ge 2 ] || usage; manifest=$2; shift 2 ;;
        --profile)       [ "$#" -ge 2 ] || usage; profile=$2; shift 2 ;;
        --verify-dir)    [ "$#" -ge 2 ] || usage; mode="verify"; verify_dir=$2; shift 2 ;;
        --from-asset)    [ "$#" -ge 2 ] || usage; mode="asset"; from_asset=$2; shift 2 ;;
        --from-upstream) mode="upstream"; shift ;;
        --list)          mode="list"; shift ;;
        --out)           [ "$#" -ge 2 ] || usage; out_dir=$2; shift 2 ;;
        --copy-licences) [ "$#" -ge 2 ] || usage; copy_licences=$2; shift 2 ;;
        --converter-dir) [ "$#" -ge 2 ] || usage; converter_dir=$2; shift 2 ;;
        --msst)          [ "$#" -ge 2 ] || usage; msst_dir=$2; shift 2 ;;
        --allow-missing) allow_missing=1; shift ;;
        --release)       allow_missing=0; shift ;;
        -h|--help)       usage ;;
        *) echo "fetch-models.sh: unknown option: $1" >&2; usage ;;
    esac
done

[ -n "$mode" ] || { echo "fetch-models.sh: specify one of --verify-dir, --from-asset, --from-upstream, or --list" >&2; exit 2; }
case "$profile" in
    default|small|all) ;;
    *) echo "fetch-models.sh: invalid --profile '$profile' (expected default, small, or all)" >&2; exit 2 ;;
esac
[ -f "$manifest" ] || { echo "fetch-models.sh: manifest not found: $manifest" >&2; exit 1; }

if [ "$mode" = "asset" ] || [ "$mode" = "upstream" ]; then
    [ -n "$out_dir" ] || { echo "fetch-models.sh: --out DIR is required for --from-asset and --from-upstream" >&2; exit 2; }
fi

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        echo "fetch-models.sh: neither sha256sum nor shasum is installed" >&2
        return 1
    fi
}

file_size_of() {
    wc -c < "$1" | tr -d '[:space:]'
}

is_hex64() {
    [[ "$1" =~ ^[0-9a-f]{64}$ ]]
}

check_safe_name() {
    local name=$1
    if [ -z "$name" ] || [[ "$name" = */* ]] || [[ "$name" = *\\* ]] || [ "$name" = "." ] || [ "$name" = ".." ]; then
        echo "fetch-models.sh: unsafe file name in manifest: '$name'" >&2
        return 1
    fi
    if printf '%s' "$name" | LC_ALL=C grep -q '[[:cntrl:]]'; then
        echo "fetch-models.sh: control character in manifest file name: '$name'" >&2
        return 1
    fi
}

# Parse [asset] fields from manifest (key = "value").
read_asset_field() {
    local wanted=$1
    awk -v key="$wanted" '
        /^\[/ { in_asset = ($0 == "[asset]"); next }
        in_asset {
            line = $0
            sub(/[[:space:]]*#.*$/, "", line)
            if (line ~ "^[[:space:]]*" key "[[:space:]]*=") {
                sub(/^[^=]*=[[:space:]]*/, "", line)
                gsub(/^[[:space:]]*"|"[[:space:]]*$/, "", line)
                print line
                exit
            }
        }
    ' "$manifest"
}

# Emit one TSV line per [[model]] table:
# id \t file_name \t size_bytes \t sha256 \t licence \t licence_file \t source_url \t source_sha256 \t config_url \t config_sha256 \t converter \t default_bundle \t status
parse_models() {
    awk '
        function unquote(s) {
            sub(/^[[:space:]]+/, "", s)
            sub(/[[:space:]]+$/, "", s)
            if (s ~ /^".*"$/) {
                s = substr(s, 2, length(s) - 2)
            }
            return s
        }
        function emit() {
            if (!in_model) return
            printf "%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s\n",
                f["id"], f["file_name"], f["size_bytes"], f["sha256"],
                f["licence"], f["licence_file"], f["converter"], f["default_bundle"],
                f["status"], f["source_url"], f["source_sha256"], f["config_url"], f["config_sha256"]
        }
        /^\[\[model\]\][[:space:]]*$/ {
            emit()
            delete f
            in_model = 1
            next
        }
        /^\[/ {
            emit()
            delete f
            in_model = 0
            next
        }
        in_model {
            line = $0
            # Strip comments only outside double quotes.
            out = ""; inq = 0
            for (i = 1; i <= length(line); i++) {
                ch = substr(line, i, 1)
                if (ch == "\"" && substr(line, i - 1, 1) != "\\") inq = !inq
                if (ch == "#" && !inq) break
                out = out ch
            }
            eq = index(out, "=")
            if (eq == 0) next
            k = substr(out, 1, eq - 1)
            v = substr(out, eq + 1)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", k)
            f[k] = unquote(v)
        }
        END { emit() }
    ' "$manifest"
}

selected_by_profile() {
    local id=$1 default_bundle=$2
    case "$profile" in
        default) [ "$default_bundle" = "true" ] ;;
        small)   [ "$id" = "beats" ] || [ "$id" = "voices" ] || [ "$id" = "separator-small" ] ;;
        all)     return 0 ;;
    esac
}

verify_file() {
    local label=$1 path=$2 expected_size=$3 expected_sha=$4 status=$5
    if [ ! -e "$path" ]; then
        echo "fetch-models.sh: missing model file for '$label': $path" >&2
        return 10
    fi
    if [ ! -f "$path" ] || [ -L "$path" ]; then
        echo "fetch-models.sh: model path is not a regular file for '$label': $path" >&2
        return 1
    fi
    if [ ! -r "$path" ]; then
        echo "fetch-models.sh: no read permission for model '$label': $path" >&2
        return 1
    fi
    if [ "$status" = "pending-conversion" ] || ! is_hex64 "$expected_sha"; then
        echo "fetch-models.sh: model '$label' has no pinned 64-hex sha256 in $manifest (status=$status)" >&2
        return 11
    fi
    if ! [[ "$expected_size" =~ ^[0-9]+$ ]]; then
        echo "fetch-models.sh: invalid size_bytes '$expected_size' for '$label'" >&2
        return 1
    fi
    local actual_size
    actual_size=$(file_size_of "$path")
    if [ "$actual_size" -lt "$expected_size" ]; then
        echo "fetch-models.sh: cut-off file for '$label': $path (got $actual_size bytes, expected $expected_size bytes)" >&2
        return 1
    fi
    if [ "$actual_size" -gt "$expected_size" ]; then
        echo "fetch-models.sh: oversized file for '$label': $path (got $actual_size bytes, expected $expected_size bytes)" >&2
        return 1
    fi
    local actual_sha
    actual_sha=$(sha256_of "$path")
    if [ "$actual_sha" != "$expected_sha" ]; then
        echo "fetch-models.sh: wrong checksum for '$label': $path (got $actual_sha, expected $expected_sha)" >&2
        return 1
    fi
    return 0
}

check_readable_dir() {
    local dir=$1
    if [ ! -d "$dir" ]; then
        echo "fetch-models.sh: directory not found: $dir" >&2
        return 10
    fi
    if [ ! -r "$dir" ] || [ ! -x "$dir" ]; then
        echo "fetch-models.sh: directory is not readable/accessible (missing permissions): $dir" >&2
        return 1
    fi
    # Verify actual access (handles ACLs or unusual filesystems).
    if ! ls "$dir" >/dev/null 2>&1; then
        echo "fetch-models.sh: cannot list directory (missing permissions): $dir" >&2
        return 1
    fi
}

download_checked() {
    local url=$1 dest=$2 expected_sha=$3 label=$4
    [[ "$url" == https://* ]] || { echo "fetch-models.sh: refusing non-HTTPS source URL for '$label': $url" >&2; return 1; }
    is_hex64 "$expected_sha" || { echo "fetch-models.sh: missing pinned source sha256 for '$label'" >&2; return 1; }
    command -v curl >/dev/null 2>&1 || { echo "fetch-models.sh: curl is required for --from-upstream" >&2; return 1; }
    local part="${dest}.part"
    rm -f "$part"
    echo "fetching $label from $url"
    if ! curl -fSL --retry 3 --retry-delay 2 --proto '=https' -o "$part" "$url"; then
        rm -f "$part"
        echo "fetch-models.sh: failed to download '$label' from $url" >&2
        return 12
    fi
    local got_sha
    got_sha=$(sha256_of "$part")
    if [ "$got_sha" != "$expected_sha" ]; then
        rm -f "$part"
        echo "fetch-models.sh: wrong checksum for downloaded source '$label' (got $got_sha, expected $expected_sha)" >&2
        return 1
    fi
    mv -f "$part" "$dest"
}

copy_licence_files() {
    local dest=$1
    local src_lic="$repo_root/packaging/licenses/models"
    [ -d "$src_lic" ] || { echo "fetch-models.sh: licence directory not found: $src_lic" >&2; return 1; }
    mkdir -p "$dest"
    cp -f "$src_lic/README.md" "$dest/README.md"
    chmod 0644 "$dest/README.md"
    while IFS='|' read -r id _file_name _size_bytes _sha256 _licence licence_file _converter default_bundle _status _rest; do
        [ -n "$id" ] || continue
        selected_by_profile "$id" "$default_bundle" || continue
        check_safe_name "$licence_file"
        [ -f "$src_lic/$licence_file" ] || { echo "fetch-models.sh: missing licence text: $src_lic/$licence_file" >&2; return 1; }
        cp -f "$src_lic/$licence_file" "$dest/$licence_file"
        chmod 0644 "$dest/$licence_file"
    done <<< "$models_data"
}

models_data=$(parse_models)
[ -n "$models_data" ] || { echo "fetch-models.sh: no [[model]] entries found in $manifest" >&2; exit 1; }

if [ "$mode" = "list" ]; then
    while IFS='|' read -r id file_name size_bytes sha256 licence licence_file converter default_bundle status source_url source_sha256 config_url config_sha256; do
        [ -n "$id" ] || continue
        check_safe_name "$file_name"
        selected_by_profile "$id" "$default_bundle" || continue
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$id" "$file_name" "$size_bytes" "$sha256" "$status" "$licence" "$licence_file"
    done <<< "$models_data"
    exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

src_dir=""
if [ "$mode" = "verify" ]; then
    if check_readable_dir "$verify_dir"; then
        :
    else
        rc=$?
        if [ "$rc" -eq 10 ] && [ "$allow_missing" -eq 1 ]; then
            echo "NOTICE: DJ models folder not found ($verify_dir); continuing without models because --allow-missing is set." >&2
            exit 0
        fi
        exit 1
    fi
    src_dir="$verify_dir"
elif [ "$mode" = "asset" ]; then
    if [ ! -e "$from_asset" ]; then
        if [ "$allow_missing" -eq 1 ]; then
            echo "NOTICE: DJ models asset not found ($from_asset); continuing without models because --allow-missing is set." >&2
            exit 0
        fi
        echo "fetch-models.sh: asset not found: $from_asset" >&2
        exit 1
    fi
    if [ -d "$from_asset" ]; then
        check_readable_dir "$from_asset" || exit 1
        src_dir="$from_asset"
    elif [ -f "$from_asset" ]; then
        if [ ! -r "$from_asset" ]; then
            echo "fetch-models.sh: asset archive is not readable: $from_asset" >&2
            exit 1
        fi
        expected_archive_sum="${from_asset}.sha256"
        if [ -f "$expected_archive_sum" ]; then
            want_sum=$(awk '{print $1; exit}' "$expected_archive_sum")
            got_sum=$(sha256_of "$from_asset")
            if [ "$want_sum" != "$got_sum" ]; then
                echo "fetch-models.sh: asset archive checksum mismatch for $from_asset (got $got_sum, expected $want_sum)" >&2
                exit 1
            fi
        fi
        unpack="$tmp/unpack"
        mkdir -p "$unpack"
        # Reject any archive member with absolute path or .. component before extracting.
        if tar -tzf "$from_asset" | awk '/^\// || /(^|\/)\.\.(\/|$)/ { bad=1 } END { exit bad }'; then
            :
        else
            echo "fetch-models.sh: refusing unsafe path in asset archive: $from_asset" >&2
            exit 1
        fi
        tar -xzf "$from_asset" -C "$unpack"
        if [ -d "$unpack/models" ]; then
            src_dir="$unpack/models"
        else
            src_dir="$unpack"
        fi
    else
        echo "fetch-models.sh: --from-asset must be a directory or .tar.gz file: $from_asset" >&2
        exit 1
    fi
fi

if [ "$mode" = "asset" ] || [ "$mode" = "upstream" ]; then
    mkdir -p "$out_dir"
    if [ ! -w "$out_dir" ]; then
        echo "fetch-models.sh: output directory is not writable: $out_dir" >&2
        exit 1
    fi
fi

count=0
skipped=0
while IFS='|' read -r id file_name size_bytes sha256 licence licence_file converter default_bundle status source_url source_sha256 config_url config_sha256; do
    [ -n "$id" ] || continue
    check_safe_name "$file_name"
    check_safe_name "$licence_file"
    selected_by_profile "$id" "$default_bundle" || continue
    count=$((count + 1))

    if [ "$mode" = "verify" ]; then
        if verify_file "$id" "$src_dir/$file_name" "$size_bytes" "$sha256" "$status"; then
            echo "ok: $id ($file_name, $size_bytes bytes)"
        else
            rc=$?
            if [ "$allow_missing" -eq 1 ] && { [ "$rc" -eq 10 ] || [ "$rc" -eq 11 ]; }; then
                echo "NOTICE: skipping '$id' ($file_name) because --allow-missing is set." >&2
                skipped=$((skipped + 1))
            else
                exit 1
            fi
        fi
    elif [ "$mode" = "asset" ]; then
        if verify_file "$id" "$src_dir/$file_name" "$size_bytes" "$sha256" "$status"; then
            staged=$(mktemp "$out_dir/.${file_name}.XXXXXX")
            cp "$src_dir/$file_name" "$staged"
            chmod 0644 "$staged"
            if ! verify_file "$id" "$staged" "$size_bytes" "$sha256" "$status"; then
                rm -f "$staged"
                exit 1
            fi
            mv -f "$staged" "$out_dir/$file_name"
            echo "staged: $id -> $out_dir/$file_name ($size_bytes bytes)"
        else
            rc=$?
            if [ "$allow_missing" -eq 1 ] && { [ "$rc" -eq 10 ] || [ "$rc" -eq 11 ]; }; then
                echo "NOTICE: skipping '$id' ($file_name) because --allow-missing is set." >&2
                skipped=$((skipped + 1))
            else
                exit 1
            fi
        fi
    elif [ "$mode" = "upstream" ]; then
        if [ "$status" = "pending-conversion" ] || ! is_hex64 "$sha256"; then
            if [ "$allow_missing" -eq 1 ]; then
                echo "NOTICE: '$id' ($file_name) is pending conversion / has no pinned sha256; skipping because --allow-missing is set." >&2
                skipped=$((skipped + 1))
                continue
            fi
            echo "fetch-models.sh: cannot build '$id' ($file_name) for release: status=$status and sha256 is not pinned in $manifest" >&2
            exit 1
        fi
        dl="$tmp/$id"
        mkdir -p "$dl"
        case "$converter" in
            none)
                staged=$(mktemp "$out_dir/.${file_name}.XXXXXX")
                if download_checked "$source_url" "$staged" "$source_sha256" "$id"; then
                    :
                else
                    rc=$?
                    rm -f "$staged"
                    if [ "$allow_missing" -eq 1 ] && [ "$rc" -eq 12 ]; then
                        echo "NOTICE: skipping '$id' ($file_name): download failed (--allow-missing)." >&2
                        skipped=$((skipped + 1))
                        continue
                    fi
                    exit 1
                fi
                chmod 0644 "$staged"
                if ! verify_file "$id" "$staged" "$size_bytes" "$sha256" "$status"; then
                    rm -f "$staged"
                    exit 1
                fi
                mv -f "$staged" "$out_dir/$file_name"
                echo "fetched: $id -> $out_dir/$file_name ($size_bytes bytes)"
                ;;
            spleeter-f16)
                conv="$converter_dir/convert-spleeter.py"
                if [ ! -f "$conv" ] || ! command -v python3 >/dev/null 2>&1; then
                    if [ "$allow_missing" -eq 1 ]; then
                        echo "NOTICE: skipping '$id' ($file_name): convert-spleeter.py or python3 is missing (--allow-missing)." >&2
                        skipped=$((skipped + 1))
                        continue
                    fi
                    [ -f "$conv" ] || { echo "fetch-models.sh: missing converter script: $conv" >&2; exit 1; }
                    echo "fetch-models.sh: python3 is required to run $conv" >&2
                    exit 1
                fi
                if download_checked "$source_url" "$dl/2stems.tar.gz" "$source_sha256" "$id"; then
                    :
                else
                    rc=$?
                    if [ "$allow_missing" -eq 1 ] && [ "$rc" -eq 12 ]; then
                        echo "NOTICE: skipping '$id' ($file_name): download failed (--allow-missing)." >&2
                        skipped=$((skipped + 1))
                        continue
                    fi
                    exit 1
                fi
                staged=$(mktemp "$out_dir/.${file_name}.XXXXXX")
                python3 "$conv" "$dl/2stems.tar.gz" "$staged" --dtype f16
                chmod 0644 "$staged"
                if ! verify_file "$id" "$staged" "$size_bytes" "$sha256" "$status"; then
                    rm -f "$staged"
                    exit 1
                fi
                mv -f "$staged" "$out_dir/$file_name"
                echo "converted: $id -> $out_dir/$file_name ($size_bytes bytes)"
                ;;
            scformer-int8)
                conv="$converter_dir/convert-scformer.py"
                if [ ! -f "$conv" ] || [ -z "$msst_dir" ] || ! command -v python3 >/dev/null 2>&1; then
                    if [ "$allow_missing" -eq 1 ]; then
                        echo "NOTICE: skipping '$id' ($file_name): convert-scformer.py, python3, or --msst DIR is missing (--allow-missing)." >&2
                        skipped=$((skipped + 1))
                        continue
                    fi
                    [ -f "$conv" ] || { echo "fetch-models.sh: missing converter script: $conv" >&2; exit 1; }
                    [ -n "$msst_dir" ] || { echo "fetch-models.sh: --msst DIR is required for scformer-int8 conversion" >&2; exit 1; }
                    echo "fetch-models.sh: python3 is required to run $conv" >&2
                    exit 1
                fi
                if download_checked "$source_url" "$dl/model.ckpt" "$source_sha256" "$id"; then
                    :
                else
                    rc=$?
                    if [ "$allow_missing" -eq 1 ] && [ "$rc" -eq 12 ]; then
                        echo "NOTICE: skipping '$id' ($file_name): download failed (--allow-missing)." >&2
                        skipped=$((skipped + 1))
                        continue
                    fi
                    exit 1
                fi
                if download_checked "$config_url" "$dl/model.yaml" "$config_sha256" "${id}-config"; then
                    :
                else
                    rc=$?
                    if [ "$allow_missing" -eq 1 ] && [ "$rc" -eq 12 ]; then
                        echo "NOTICE: skipping '$id' ($file_name): config download failed (--allow-missing)." >&2
                        skipped=$((skipped + 1))
                        continue
                    fi
                    exit 1
                fi
                staged=$(mktemp "$out_dir/.${file_name}.XXXXXX")
                python3 "$conv" --ckpt "$dl/model.ckpt" --yaml "$dl/model.yaml" --msst "$msst_dir" --out "$staged" --chunk-size 352800 --optimize int8-loop7
                chmod 0644 "$staged"
                if ! verify_file "$id" "$staged" "$size_bytes" "$sha256" "$status"; then
                    rm -f "$staged"
                    exit 1
                fi
                mv -f "$staged" "$out_dir/$file_name"
                echo "converted: $id -> $out_dir/$file_name ($size_bytes bytes)"
                ;;
            *)
                echo "fetch-models.sh: unknown converter '$converter' for '$id'" >&2
                exit 1
                ;;
        esac
    fi
done <<< "$models_data"

if [ "$count" -eq 0 ]; then
    echo "fetch-models.sh: no models matched profile '$profile' in $manifest" >&2
    exit 1
fi

if [ -n "$copy_licences" ]; then
    copy_licence_files "$copy_licences"
fi

if [ "$skipped" -gt 0 ]; then
    echo "NOTICE: $skipped of $count model(s) skipped for profile '$profile' (--allow-missing)." >&2
fi
