#!/bin/sh
# In the builder: the licence list of the crates chiltuipa links, and the
# licence expression for the rpm. Reads /src (Chilpa with the crate in it).
set -eu
out=/out/licenses
mkdir -p "$out"
cd /src
cargo about generate --locked --manifest-path crates/chiltuipa/Cargo.toml -c /packaging/licenses/about.toml /packaging/licenses/about.hbs -o "$out/THIRD-PARTY-LICENSES.txt"
grep -q "Mozilla Public License Version 2.0" "$out/THIRD-PARTY-LICENSES.txt"
rev=$(git -C /src rev-parse HEAD)
{
  printf '\nPatched copies shipped from Chilpa\n'
  printf '==================================\n'
  printf 'These MPL-2.0 crates are built from patched copies under vendor/ in Chilpa:\n'
  printf '  - symphonia-format-isomp4 (MPL-2.0): https://github.com/vicrodh/chilpa/tree/%s/vendor/symphonia-format-isomp4\n' "$rev"
  printf '  - symphonia-format-ogg (MPL-2.0): https://github.com/vicrodh/chilpa/tree/%s/vendor/symphonia-format-ogg\n' "$rev"
} >> "$out/THIRD-PARTY-LICENSES.txt"
cargo about generate --locked --manifest-path crates/chiltuipa/Cargo.toml -c /packaging/licenses/about.toml --format json 2>/dev/null \
  | jq -r '[.licenses[].id] + ["MIT"] | unique | join(" AND ")' > "$out/expression.txt"
cp /src/LICENSE "$out/LICENSE.chilpa"
cp /repo/LICENSE "$out/LICENSE"
cat "$out/expression.txt"
