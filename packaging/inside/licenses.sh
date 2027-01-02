#!/bin/sh
# In the builder: the licence list of the crates chiltuipa links, and the
# licence expression for the rpm. Reads /src (Chilpa with the crate in it).
set -eu
out=/out/licenses
mkdir -p "$out"
cd /src
cargo about generate --locked --manifest-path crates/chiltuipa/Cargo.toml -c /packaging/licenses/about.toml /packaging/licenses/about.hbs -o "$out/THIRD-PARTY-LICENSES.txt"
grep -q "Mozilla Public License Version 2.0" "$out/THIRD-PARTY-LICENSES.txt"
rev=$(sed -n 's/^chilpa-api = .*rev = "\([0-9a-f]*\)".*/\1/p' /repo/Cargo.toml | head -n 1)
test -n "$rev" || { echo "licenses: could not read chilpa-api rev from /repo/Cargo.toml" >&2; exit 1; }
{
  printf '\nPatched copies shipped from Chilpa\n'
  printf '==================================\n'
  printf 'These MPL-2.0 crates are built from patched copies under vendor/ in Chilpa:\n'
  printf '  - symphonia-format-isomp4 (MPL-2.0): https://github.com/vicrodh/chilpa/tree/%s/vendor/symphonia-format-isomp4\n' "$rev"
  printf '  - symphonia-format-ogg (MPL-2.0): https://github.com/vicrodh/chilpa/tree/%s/vendor/symphonia-format-ogg\n' "$rev"
} >> "$out/THIRD-PARTY-LICENSES.txt"
json_tmp=$(mktemp)
trap 'rm -f -- "$json_tmp"' EXIT
cargo about generate --locked --manifest-path crates/chiltuipa/Cargo.toml -c /packaging/licenses/about.toml --format json > "$json_tmp" 2>/dev/null
jq -r '[.licenses[].id] + ["MIT"] | unique | join(" AND ")' "$json_tmp" > "$out/expression.txt"
test -s "$out/expression.txt" || { echo "licenses: expression.txt is empty" >&2; exit 1; }
spec_default=$(sed -n 's/^%global crate_licenses_default //p' /packaging/rpm/chiltuipa.spec | head -n 1)
got_expr=$(cat "$out/expression.txt")
if [ -z "$spec_default" ]; then
  echo "WARNING: could not read crate_licenses_default from /packaging/rpm/chiltuipa.spec" >&2
elif [ "$got_expr" != "$spec_default" ]; then
  echo "WARNING: the licences of the crates changed to: $got_expr; update crate_licenses_default in packaging/rpm/chiltuipa.spec (currently: $spec_default)" >&2
fi
cp /src/LICENSE "$out/LICENSE.chilpa"
cp /repo/LICENSE "$out/LICENSE"
cat "$out/expression.txt"
