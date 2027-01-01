#!/bin/bash
# Tests for .github/scripts/package-licences.sh using local JSON and packaging fixtures.
set -euo pipefail
export LC_ALL=C

here=$(cd "$(dirname "$0")" && pwd)
tool="$here/../package-licences.sh"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

fail=0
pass=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $1" >&2; fail=$((fail + 1)); }

write_meta() { # path json
    printf '%s\n' "$2" > "$1"
}

make_fixture_root() { # dir expr
    local d=$1 expr=$2 dep5
    dep5=$(printf '%s' "$expr" | sed 's/ AND / and /g')
    mkdir -p "$d/packaging/rpm" "$d/packaging/aur" "$d/packaging/flatpak" "$d/packaging/homebrew" "$d/packaging/inside"
    printf '%%global crate_licenses_default %s\n' "$expr" > "$d/packaging/rpm/chiltuipa.spec"
    printf "license=('%s')\n" "$expr" > "$d/packaging/aur/PKGBUILD"
    printf '\tlicense = %s\n' "$expr" > "$d/packaging/aur/.SRCINFO"
    printf '  <project_license>%s</project_license>\n' "$expr" > "$d/packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml"
    {
        printf '  license all_of: [\n'
        printf '%s' "$expr" | awk -F' AND ' '{
            for (i = 1; i <= NF; i++) {
                if ($i ~ / WITH /) {
                    split($i, p, " WITH ")
                    printf "    { \"%s\" => { with: \"%s\" } },\n", p[1], p[2]
                } else {
                    printf "    \"%s\",\n", $i
                }
            }
        }'
        printf '  ]\n'
    } > "$d/packaging/homebrew/chiltuipa.rb"
    cat > "$d/packaging/inside/deb.sh" <<EOF
Files: *
Copyright: 2026 Test
License: $dep5

Files: usr/lib/chiltuipa/sqlite/*
License: blessing
EOF
}

# Build synthetic metadata for all five triples.
# Linux includes linux-only (Unlicense); macOS and Windows do not.
# Dev-dep (GPL-3.0-only), build-dep (BSL-1.0), and proc-macro (LGPL-3.0-only) must be ignored.
meta_for() { # os_extra_node os_extra_pkg os_extra_node_entry
    local extra_dep=$1 extra_pkg=$2 extra_node=${3:-}
    cat <<EOF
{
  "packages": [
    {"id": "root", "name": "chiltuipa", "version": "0.1.0", "license": "MIT", "targets": [{"kind": ["bin"]}]},
    {"id": "dual", "name": "dual", "version": "1.0.0", "license": "Apache-2.0 OR GPL-2.0-only", "targets": [{"kind": ["lib"]}]},
    {"id": "slash", "name": "slash", "version": "1.0.0", "license": "MIT/Apache-2.0", "targets": [{"kind": ["lib"]}]},
    {"id": "combo", "name": "combo", "version": "1.0.0", "license": "(Apache-2.0 OR MIT) AND BSD-3-Clause", "targets": [{"kind": ["lib"]}]},
    {"id": "with_exc", "name": "with_exc", "version": "1.0.0", "license": "Apache-2.0 WITH LLVM-exception", "targets": [{"kind": ["lib"]}]},
    {"id": "mpl_crate", "name": "mpl_crate", "version": "0.5.5", "license": "MPL-2.0", "repository": "https://example.invalid/mpl", "source": "git+https://example.invalid/patched?rev=deadbeef#deadbeef", "targets": [{"kind": ["lib"]}]},
    {"id": "dev_only", "name": "dev_only", "version": "1.0.0", "license": "GPL-3.0-only", "targets": [{"kind": ["lib"]}]},
    {"id": "build_only", "name": "build_only", "version": "1.0.0", "license": "BSL-1.0", "targets": [{"kind": ["lib"]}]},
    {"id": "pm_only", "name": "pm_only", "version": "1.0.0", "license": "LGPL-3.0-only", "targets": [{"kind": ["proc-macro"]}]}
    ${extra_pkg:+, $extra_pkg}
  ],
  "resolve": {
    "nodes": [
      {
        "id": "root",
        "deps": [
          {"pkg": "dual", "dep_kinds": [{"kind": null}]},
          {"pkg": "slash", "dep_kinds": [{"kind": null}]},
          {"pkg": "combo", "dep_kinds": [{"kind": null}]},
          {"pkg": "with_exc", "dep_kinds": [{"kind": null}]},
          {"pkg": "mpl_crate", "dep_kinds": [{"kind": null}]},
          {"pkg": "dev_only", "dep_kinds": [{"kind": "dev"}]},
          {"pkg": "build_only", "dep_kinds": [{"kind": "build"}]},
          {"pkg": "pm_only", "dep_kinds": [{"kind": null}]}
          ${extra_dep:+, $extra_dep}
        ]
      },
      {"id": "dual", "deps": []},
      {"id": "slash", "deps": []},
      {"id": "combo", "deps": []},
      {"id": "with_exc", "deps": []},
      {"id": "mpl_crate", "deps": []},
      {"id": "dev_only", "deps": []},
      {"id": "build_only", "deps": []},
      {"id": "pm_only", "deps": []}
      ${extra_node:+, $extra_node}
    ]
  }
}
EOF
}

mkdir -p "$tmp/meta"
linux_dep='{"pkg": "lnx", "dep_kinds": [{"kind": null}]}'
linux_pkg='{"id": "lnx", "name": "lnx", "version": "1.0.0", "license": "Unlicense", "targets": [{"kind": ["lib"]}]}'
linux_node='{"id": "lnx", "deps": []}'
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
    write_meta "$tmp/meta/$t.json" "$(meta_for "$linux_dep" "$linux_pkg" "$linux_node")"
done
for t in aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-msvc; do
    write_meta "$tmp/meta/$t.json" "$(meta_for "" "")"
done

want_union="Apache-2.0 AND Apache-2.0 WITH LLVM-exception AND BSD-3-Clause AND MIT AND MPL-2.0 AND Unlicense"
want_mac="Apache-2.0 AND Apache-2.0 WITH LLVM-exception AND BSD-3-Clause AND MIT AND MPL-2.0"

got_union=$("$tool" expr --metadata "$tmp/meta")
[ "$got_union" = "$want_union" ] && ok || bad "union expr: got '$got_union', want '$want_union'"

got_mac=$("$tool" expr --platform aarch64-apple-darwin --metadata "$tmp/meta")
[ "$got_mac" = "$want_mac" ] && ok || bad "macos expr: got '$got_mac', want '$want_mac'"

mpl_out=$("$tool" mpl --metadata "$tmp/meta")
grep -q "patched git source: git+https://example.invalid/patched" <<<"$mpl_out" && ok || bad "mpl patched git source missing: $mpl_out"

make_fixture_root "$tmp/good" "$want_union"
"$tool" check --metadata "$tmp/meta" --root "$tmp/good" >/dev/null && ok || bad "check failed on matching fixture"

# Each stale field must fail check.
for label in rpm pkgbuild srcinfo metainfo homebrew deb; do
    cp -r "$tmp/good" "$tmp/bad-$label"
    case $label in
        rpm) sed -i 's/crate_licenses_default .*/crate_licenses_default MIT/' "$tmp/bad-$label/packaging/rpm/chiltuipa.spec" ;;
        pkgbuild) printf "license=('MIT')\n" > "$tmp/bad-$label/packaging/aur/PKGBUILD" ;;
        srcinfo) printf '\tlicense = MIT\n' > "$tmp/bad-$label/packaging/aur/.SRCINFO" ;;
        metainfo) printf '  <project_license>MIT</project_license>\n' > "$tmp/bad-$label/packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml" ;;
        homebrew) printf '  license "MIT"\n' > "$tmp/bad-$label/packaging/homebrew/chiltuipa.rb" ;;
        deb) sed -i 's/^License: Apache-2.0.*/License: MIT/' "$tmp/bad-$label/packaging/inside/deb.sh" ;;
    esac
    if "$tool" check --metadata "$tmp/meta" --root "$tmp/bad-$label" >/dev/null 2>&1; then
        bad "check should have failed for stale $label"
    else
        ok
    fi
done

# Missing source/repository on MPL-2.0 crate must fail.
mkdir -p "$tmp/meta-nompl"
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-msvc; do
    sed 's/"repository": "[^"]*", "source": "[^"]*", //' "$tmp/meta/$t.json" > "$tmp/meta-nompl/$t.json"
done
if "$tool" mpl --metadata "$tmp/meta-nompl" >/dev/null 2>&1; then
    bad "mpl should have failed when MPL-2.0 crate has no repository or source"
else
    ok
fi

# Missing license field on linked crate must fail (both on all targets and on Windows only).
mkdir -p "$tmp/meta-nolic"
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-msvc; do
    sed 's/"license": "MPL-2.0", //' "$tmp/meta/$t.json" > "$tmp/meta-nolic/$t.json"
done
if "$tool" expr --metadata "$tmp/meta-nolic" >/dev/null 2>&1; then
    bad "expr should have failed when linked crate lacks license"
else
    ok
fi

cp -r "$tmp/meta" "$tmp/meta-win-nolic"
sed 's/"license": "MPL-2.0", //' "$tmp/meta/x86_64-pc-windows-msvc.json" > "$tmp/meta-win-nolic/x86_64-pc-windows-msvc.json"
if "$tool" check --metadata "$tmp/meta-win-nolic" --root "$tmp/good" >/dev/null 2>&1; then
    bad "check should have failed when only Windows crate lacks license"
else
    ok
fi

# Missing metadata file for Windows only must fail check and mpl.
cp -r "$tmp/meta" "$tmp/meta-win-missing"
rm -f "$tmp/meta-win-missing/x86_64-pc-windows-msvc.json"
if "$tool" check --metadata "$tmp/meta-win-missing" --root "$tmp/good" >/dev/null 2>&1; then
    bad "check should have failed when only Windows metadata file is missing"
else
    ok
fi
if "$tool" mpl --metadata "$tmp/meta-win-missing" >/dev/null 2>&1; then
    bad "mpl should have failed when only Windows metadata file is missing"
else
    ok
fi

# Invalid JSON for Windows only must fail check and mpl.
cp -r "$tmp/meta" "$tmp/meta-win-badjson"
printf '{bad json\n' > "$tmp/meta-win-badjson/x86_64-pc-windows-msvc.json"
if "$tool" check --metadata "$tmp/meta-win-badjson" --root "$tmp/good" >/dev/null 2>&1; then
    bad "check should have failed when only Windows metadata is invalid JSON"
else
    ok
fi
if "$tool" mpl --metadata "$tmp/meta-win-badjson" >/dev/null 2>&1; then
    bad "mpl should have failed when only Windows metadata is invalid JSON"
else
    ok
fi

# Empty metadata file for Windows only must fail check and mpl.
cp -r "$tmp/meta" "$tmp/meta-win-empty"
: > "$tmp/meta-win-empty/x86_64-pc-windows-msvc.json"
if "$tool" check --metadata "$tmp/meta-win-empty" --root "$tmp/good" >/dev/null 2>&1; then
    bad "check should have failed when only Windows metadata is empty"
else
    ok
fi
if "$tool" mpl --metadata "$tmp/meta-win-empty" >/dev/null 2>&1; then
    bad "mpl should have failed when only Windows metadata is empty"
else
    ok
fi

# A target with no MPL-2.0 crates must still pass mpl and check.
cp -r "$tmp/meta" "$tmp/meta-win-nompl"
sed 's/"license": "MPL-2.0"/"license": "MIT"/' "$tmp/meta/x86_64-pc-windows-msvc.json" > "$tmp/meta-win-nompl/x86_64-pc-windows-msvc.json"
"$tool" mpl --metadata "$tmp/meta-win-nompl" >/dev/null && ok || bad "mpl should pass when one target has no MPL-2.0 crates"
"$tool" check --metadata "$tmp/meta-win-nompl" --root "$tmp/good" >/dev/null && ok || bad "check should pass when one target has no MPL-2.0 crates"

echo "package-licences-test: $pass passed, $fail failed"
[ "$fail" = 0 ]
