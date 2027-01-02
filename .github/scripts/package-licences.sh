#!/bin/bash
# Checks that every package licence field matches the licences of the Rust crates
# actually linked into chiltuipa across the shipped target triples (normal
# dependencies only; dev-dependencies, build-dependencies and proc-macro crates
# are excluded).
#
#   package-licences.sh expr      [--platform TRIPLE] [--metadata DIR]
#   package-licences.sh platforms [--metadata DIR]
#   package-licences.sh mpl       [--metadata DIR]
#   package-licences.sh check     [--metadata DIR] [--root DIR]
#
# --metadata DIR reads DIR/<triple>.json instead of running cargo metadata
# (used by tests and offline runs).
# --root DIR checks packaging files under DIR instead of the repository root.
set -euo pipefail
export LC_ALL=C

repo=$(cd "$(dirname "$0")/../.." && pwd)
TARGETS=(
    x86_64-unknown-linux-gnu
    aarch64-unknown-linux-gnu
    aarch64-apple-darwin
    x86_64-apple-darwin
    x86_64-pc-windows-msvc
)

cmd=${1:?usage: package-licences.sh expr|platforms|mpl|check [--platform TRIPLE] [--metadata DIR] [--root DIR]}
shift
platform=""
meta_dir=""
root="$repo"
while [ $# -gt 0 ]; do
    case $1 in
        --platform) platform=${2:?}; shift 2 ;;
        --metadata) meta_dir=${2:?}; shift 2 ;;
        --root) root=${2:?}; shift 2 ;;
        *) echo "package-licences: unknown argument: $1" >&2; exit 2 ;;
    esac
done

JQ_LINKED='
def linked_ids:
    (.packages | map({(.id): .}) | add) as $pkgs
    | (.resolve.nodes | map({(.id): .}) | add) as $nodes
    | (.packages | map(select(.name == "chiltuipa")) | if length == 1 then .[0].id else error("expected exactly one chiltuipa package") end) as $root
    | {seen: {}, queue: [$root]}
    | until((.queue | length) == 0;
        .queue[0] as $id
        | .queue = .queue[1:]
        | if .seen[$id] then .
          else
            $pkgs[$id] as $p
            | if ($id != $root) and ([$p.targets[]?.kind[]?] | any(. == "proc-macro")) then .
              else
                .seen[$id] = true
                | .queue += [
                    ($nodes[$id].deps // [])[]
                    | select([(.dep_kinds // [])[].kind] | any(. == null))
                    | .pkg
                  ]
              end
          end)
    | .seen | keys_unsorted;
'

JQ_EXPR=$JQ_LINKED'
def tokenize:
    gsub("/"; " OR ")
    | [match("\\(|\\)|\\bWITH\\b|\\bAND\\b|\\bOR\\b|[A-Za-z0-9._+-]+"; "g").string];

def is_bad:
    test("^(A?L?GPL|BSL-1\\.0$|0BSD$)");

def score:
    [
        (map(select(is_bad)) | length),
        (map(select(. != "MIT" and . != "Apache-2.0")) | length),
        length,
        (map(select(. != "MIT")) | length),
        (sort | join(" "))
    ];

def parse($kind):
    if $kind == "atom" then
        if .pos >= (.toks | length) then error("unexpected end of SPDX expression: \(.raw)")
        elif .toks[.pos] == "(" then
            .pos += 1 | parse("or")
            | if .pos >= (.toks | length) or .toks[.pos] != ")" then error("missing closing parenthesis in SPDX expression: \(.raw)")
              else .pos += 1 end
        elif .toks[.pos] == ")" or .toks[.pos] == "AND" or .toks[.pos] == "OR" or .toks[.pos] == "WITH" then
            error("unexpected token \"\(.toks[.pos])\" in SPDX expression: \(.raw)")
        else
            .toks[.pos] as $id | .pos += 1
            | if .pos < (.toks | length) and .toks[.pos] == "WITH" then
                .pos += 1
                | if .pos >= (.toks | length) then error("missing exception after WITH in SPDX expression: \(.raw)")
                  else .val = ["\($id) WITH \(.toks[.pos])"] | .pos += 1 end
              else
                .val = [$id]
              end
        end
    elif $kind == "and" then
        parse("atom") | .val as $acc
        | {toks: .toks, pos: .pos, raw: .raw, acc: $acc}
        | until(.pos >= (.toks | length) or .toks[.pos] != "AND";
            .pos += 1
            | .acc as $prev
            | parse("atom")
            | .acc = (($prev + .val) | unique))
        | {toks: .toks, pos: .pos, raw: .raw, val: .acc}
    else
        parse("and") | .val as $first
        | {toks: .toks, pos: .pos, raw: .raw, opts: [$first]}
        | until(.pos >= (.toks | length) or .toks[.pos] != "OR";
            .pos += 1
            | .opts as $prev
            | parse("and")
            | .opts = ($prev + [.val]))
        | {toks: .toks, pos: .pos, raw: .raw, val: (.opts | min_by(score))}
    end;

def choose_spdx:
    . as $raw
    | {toks: tokenize, pos: 0, raw: $raw, val: []}
    | parse("or")
    | if .pos != (.toks | length) then error("trailing token \"\(.toks[.pos])\" in SPDX expression: \($raw)")
      else .val end;

(.packages | map({(.id): .}) | add) as $pkgs
| linked_ids
| map($pkgs[.])
| map(
    if (.license // "") == "" then
        error("linked crate \(.name) \(.version) has no SPDX license field")
    else
        .license | choose_spdx
    end
  )
| add
| unique
| .[]
'

JQ_MPL=$JQ_LINKED'
(.packages | map({(.id): .}) | add) as $pkgs
| linked_ids
| map($pkgs[.])
| map(select((.license // "") | test("(^|[^A-Za-z0-9])MPL-2\\.0([^A-Za-z0-9]|$)")))
| .[]
| [
    .name,
    .version,
    (.repository // ""),
    (.source // "")
  ]
| @tsv
'

load_meta() { # triple -> writes metadata JSON to stdout
    local t=$1
    if [ -n "$meta_dir" ]; then
        local f="$meta_dir/$t.json"
        [ -f "$f" ] || { echo "package-licences: missing metadata file $f" >&2; return 1; }
        cat "$f"
    else
        cargo metadata --locked --format-version 1 --filter-platform "$t" --manifest-path "$root/Cargo.toml"
    fi
}

target_ids() { # triple -> sorted unique licence IDs, one per line
    load_meta "$1" | jq -er "$JQ_EXPR" | sort -u
}

tmpfiles=()
cleanup() {
    local f
    for f in "${tmpfiles[@]:-}"; do
        if [ -n "$f" ]; then rm -f -- "$f"; fi
    done
}
trap cleanup EXIT

union_expr() { # -> single " AND "-joined SPDX expression across TARGETS
    local tmp t
    tmp=$(mktemp) || return 1
    tmpfiles+=("$tmp")
    for t in "${TARGETS[@]}"; do
        target_ids "$t" >> "$tmp" || return 1
    done
    [ -s "$tmp" ] || return 1
    sort -u "$tmp" | paste -sd$'\n' - | jq -Rrs 'split("\n") | map(select(length > 0)) | unique | join(" AND ")'
}

check_mpl() {
    local tmp meta t bad=0 name ver repo_url src_url
    tmp=$(mktemp) || return 1
    tmpfiles+=("$tmp")
    meta=$(mktemp) || return 1
    tmpfiles+=("$meta")
    for t in "${TARGETS[@]}"; do
        load_meta "$t" > "$meta" || return 1
        [ -s "$meta" ] || { echo "package-licences: empty metadata for $t" >&2; return 1; }
        jq -r "$JQ_MPL" "$meta" >> "$tmp" || return 1
    done
    while IFS=$'\t' read -r name ver repo_url src_url; do
        [ -n "$name" ] || continue
        if [ -z "$repo_url" ] && [ -z "$src_url" ]; then
            echo "FAIL: MPL-2.0 crate $name $ver has no repository or source URL" >&2
            bad=1
        elif [[ $src_url == git+* ]]; then
            printf '%s %s (patched git source: %s; upstream: %s)\n' "$name" "$ver" "$src_url" "${repo_url:-none}"
        else
            printf '%s %s (%s)\n' "$name" "$ver" "${repo_url:-$src_url}"
        fi
    done < <(sort -u "$tmp")
    return "$bad"
}

check_field() { # label actual expected
    if [ "$2" != "$3" ]; then
        echo "FAIL: $1" >&2
        echo "  actual:   $2" >&2
        echo "  expected: $3" >&2
        return 1
    fi
    echo "ok: $1"
}

check_all() {
    local expected dep5 bad=0 f got
    expected=$(union_expr) || return 1
    if [ -z "$expected" ]; then
        echo "FAIL: computed empty expected licence expression" >&2
        return 1
    fi
    dep5=$(printf '%s' "$expected" | sed 's/ AND / and /g')

    # 1. RPM spec (Fedora, generic, rhel9)
    f="$root/packaging/rpm/chiltuipa.spec"
    got=$(sed -n 's/^%global crate_licenses_default //p' "$f" | head -n 1)
    check_field "packaging/rpm/chiltuipa.spec (crate_licenses_default)" "$got" "$expected" || bad=1

    # 2. Arch PKGBUILD
    f="$root/packaging/aur/PKGBUILD"
    got=$(sed -n "s/^license=('\\(.*\\)')$/\\1/p" "$f" | head -n 1)
    check_field "packaging/aur/PKGBUILD (license)" "$got" "$expected" || bad=1

    # 3. Arch .SRCINFO
    f="$root/packaging/aur/.SRCINFO"
    got=$(sed -n 's/^[[:space:]]*license = //p' "$f" | head -n 1)
    check_field "packaging/aur/.SRCINFO (license)" "$got" "$expected" || bad=1

    # 4. Flatpak / AppImage / Linux archive AppStream metainfo
    f="$root/packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml"
    got=$(sed -n 's|^[[:space:]]*<project_license>\(.*\)</project_license>[[:space:]]*$|\1|p' "$f" | head -n 1)
    check_field "packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml (project_license)" "$got" "$expected" || bad=1

    # 5. Homebrew formula (license all_of: [...])
    f="$root/packaging/homebrew/chiltuipa.rb"
    if got=$(awk '
        /^[[:space:]]*license all_of: \[/ { saw_all_of = 1; in_block = 1; next }
        in_block && /^[[:space:]]*\]/ { in_block = 0; exit }
        in_block {
            line = $0
            sub(/^[[:space:]]+/, "", line)
            sub(/,[[:space:]]*$/, "", line)
            if (line == "" || line ~ /^#/) next
            if (line ~ /^\{[[:space:]]*"[^"]+"[[:space:]]*=>[[:space:]]*\{[[:space:]]*with:[[:space:]]*"[^"]+"[[:space:]]*\}[[:space:]]*\}$/) {
                id = line; sub(/^\{[[:space:]]*"/, "", id); sub(/".*$/, "", id)
                exc = line; sub(/^.*with:[[:space:]]*"/, "", exc); sub(/".*$/, "", exc)
                print id " WITH " exc
            } else if (line ~ /^"[^"]+"$/) {
                id = line; sub(/^"/, "", id); sub(/"$/, "", id)
                print id
            } else {
                print "UNPARSED:" line > "/dev/stderr"
                bad = 1
            }
        }
        /^[[:space:]]*license "/ && !saw_all_of {
            id = $0; sub(/^[[:space:]]*license "/, "", id); sub(/"[[:space:]]*$/, "", id)
            single = id
        }
        END {
            if (!saw_all_of && single != "") print single
            exit bad
        }
    ' "$f" | sort -u | paste -sd$'\n' - | jq -Rrs 'split("\n") | map(select(length > 0)) | unique | join(" AND ")'); then
        check_field "packaging/homebrew/chiltuipa.rb (license all_of)" "$got" "$expected" || bad=1
    else
        echo "FAIL: packaging/homebrew/chiltuipa.rb (could not parse license all_of block)" >&2
        bad=1
    fi

    # 6. Debian copyright template in deb.sh (Files: * stanza, DEP-5 lowercase "and")
    f="$root/packaging/inside/deb.sh"
    got=$(awk '
        /^Files: \*$/ { in_star = 1; next }
        in_star && /^$/ { in_star = 0 }
        in_star && /^License: / { sub(/^License: /, ""); print; exit }
    ' "$f")
    check_field "packaging/inside/deb.sh (Files: * License)" "$got" "$dep5" || bad=1

    # 7. Every linked MPL-2.0 crate has a source or repository URL
    if ! check_mpl >/dev/null; then
        bad=1
    else
        echo "ok: MPL-2.0 linked crates all have source/repository URLs"
    fi

    return "$bad"
}

case $cmd in
    expr)
        if [ -n "$platform" ]; then
            target_ids "$platform" | paste -sd$'\n' - | jq -Rrs 'split("\n") | map(select(length > 0)) | unique | join(" AND ")'
        else
            union_expr
        fi ;;
    platforms)
        for t in "${TARGETS[@]}"; do
            e=$(target_ids "$t" | paste -sd$'\n' - | jq -Rrs 'split("\n") | map(select(length > 0)) | unique | join(" AND ")') || exit 1
            printf '%s: %s\n' "$t" "$e"
        done ;;
    mpl)
        check_mpl ;;
    check)
        check_all ;;
    *)
        echo "package-licences: unknown command: $cmd" >&2
        exit 2 ;;
esac
