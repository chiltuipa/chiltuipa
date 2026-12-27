#!/bin/bash
# Test of packaging/site/install/build.sh against stored answers of GitHub's release API.
#   tools/tests/install-page/test.sh
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); repo=$(cd "$here/../../.." && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
fail=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }

# 1. a whole release
"$repo/packaging/site/install/build.sh" "$here/release-full.json" "$tmp/full" >/dev/null 2>&1; rc=$?
[ $rc = 0 ] && ok "whole release: status 0" || bad "whole release: status $rc"
page=$tmp/full/index.html
tag=$(jq -r .tag_name "$here/release-full.json"); date=$(jq -r .published_at "$here/release-full.json" | cut -c1-10)
grep -q "Version <strong>${tag#v}</strong>, released $date" "$page" && ok "version and date come from the release" || bad "version and date"
for n in $(jq -r '.assets[] | select(.name != "SHA256SUMS" and (.name | endswith(".rpm") | not)) | .name' "$here/release-full.json"); do
    grep -qF "$n" "$page" && ok "file name $n" || bad "file name $n missing"
    sha=$(jq -r --arg n "$n" '.assets[] | select(.name==$n) | .digest' "$here/release-full.json" | sed 's/^sha256://')
    grep -qF "$sha" "$page" && ok "checksum of $n" || bad "checksum of $n"
done
grep -q "15.4 MB" "$page" && ok "sizes shown" || bad "sizes"
[ ! -e "$tmp/full/MISSING" ] && ok "no MISSING file" || bad "MISSING exists"
# nothing is piped into a shell, nothing comes from elsewhere
grep -Eq '\|[[:space:]]*(sudo[[:space:]]+)?(ba|z|da)?sh\b' "$page" && bad "a pipe into a shell" || ok "no pipe into a shell"
grep -Eq '(src|href)="https?://[^"]*"' <(grep -E '<(script|link|img|iframe)' "$page") && bad "a script, style, font or image from elsewhere" || ok "nothing loaded from elsewhere"
grep -q '<script src' "$page" && bad "external script" || ok "the only script is inline"
grep -qi 'cookie\|analytics' <(grep -v 'No cookies' "$page") && bad "cookie or analytics" || ok "no cookies, no analytics"
grep -q 'lang="en"' "$page" && grep -q 'prefers-color-scheme: dark' "$page" && ok "language and dark mode" || bad "language or dark mode"
# no version stands in the source
if grep -rEn '[0-9]+\.[0-9]+\.[0-9]+' "$repo/packaging/site/install/build.sh" "$repo/packaging/site/install/config.env" "$repo/packaging/site/install/style.css" | grep -v 'WCAG\|v1\.2\.3\|1\.1\|0\.3\.50\|glibc' | grep -q .; then bad "a version number stands in the source"; else ok "no version number in the source"; fi

# 2. a release without the AppImage: the line goes, the page is written, the status is 3
"$repo/packaging/site/install/build.sh" "$here/release-missing-appimage.json" "$tmp/miss" >/dev/null 2>&1; rc=$?
[ $rc = 3 ] && ok "release without AppImage: status 3 (red)" || bad "release without AppImage: status $rc, wanted 3"
[ -s "$tmp/miss/index.html" ] && ok "the page is still written" || bad "no page"
grep -qx appimage "$tmp/miss/MISSING" && ok "MISSING names the AppImage" || bad "MISSING"
grep -q 'chmod +x' "$tmp/miss/index.html" && bad "an AppImage line is still there" || ok "the AppImage lines are gone"
grep -q 'sudo apt install ./chiltuipa_' "$tmp/miss/index.html" && ok "the deb block is still there" || bad "deb block"

# 2b. Homebrew: install in the macOS block, update and removal in their lists; without the macOS file no Homebrew line there
mac() { sed -n '/id="macos"/,/id="windows"/p' "$1"; }
mac "$page" | grep -q 'brew install chiltuipa/tap/chiltuipa' && ok "Homebrew line in the macOS block" || bad "Homebrew line in the macOS block"
grep -q 'brew update &amp;&amp; brew upgrade chiltuipa' "$page" && ok "Homebrew update" || bad "Homebrew update"
grep -q 'brew uninstall chiltuipa' "$page" && ok "Homebrew removal" || bad "Homebrew removal"
jq 'del(.assets[] | select(.name | endswith("-macos-arm64.tar.gz")))' "$here/release-full.json" > "$tmp/nomac.json"
"$repo/packaging/site/install/build.sh" "$tmp/nomac.json" "$tmp/nomac" >/dev/null 2>&1; rc=$?
[ $rc = 3 ] && ! grep -Eq 'brew (install|upgrade|uninstall)' "$tmp/nomac/index.html" && ok "no macOS file: red, and no Homebrew line anywhere" || bad "no macOS file: status $rc, or a Homebrew line is still there"
mac "$page" | grep -q 'shasum -a 256 -c' && mac "$page" | grep -q 'curl -fLO .*macos-arm64' && ok "the way without Homebrew is there" || bad "the way without Homebrew"

# 3. a file without a checksum counts as missing
jq '(.assets[] | select(.name | endswith(".deb")) | .digest) = null' "$here/release-full.json" > "$tmp/nodigest.json"
"$repo/packaging/site/install/build.sh" "$tmp/nodigest.json" "$tmp/nd" >/dev/null 2>&1; rc=$?
[ $rc = 3 ] && grep -q 'no checksum' "$tmp/nd/MISSING" && ok "file without checksum: red" || bad "file without checksum: status $rc"

# 4. a hostile answer: markup in tag, date, a file name, an address; each is refused and nothing of it reaches the page
jq '.tag_name = "v0.3.0<script>alert(1)</script>"' "$here/release-full.json" > "$tmp/h1.json"
"$repo/packaging/site/install/build.sh" "$tmp/h1.json" "$tmp/h1" >/dev/null 2>&1; rc=$?
[ $rc = 2 ] && [ ! -e "$tmp/h1/index.html" ] && ok "hostile tag: refused, no page" || bad "hostile tag: status $rc"
jq '.published_at = "2026-12-25\"><img src=x onerror=alert(1)>"' "$here/release-full.json" > "$tmp/h2.json"
"$repo/packaging/site/install/build.sh" "$tmp/h2.json" "$tmp/h2" >/dev/null 2>&1; rc=$?
[ $rc = 2 ] && [ ! -e "$tmp/h2/index.html" ] && ok "hostile date: refused, no page" || bad "hostile date: status $rc"
jq '(.assets[] | select(.name | endswith(".AppImage")) | .name) = "chiltuipa-1;rm -rf ~-x86_64.AppImage"' "$here/release-full.json" > "$tmp/h3.json"
"$repo/packaging/site/install/build.sh" "$tmp/h3.json" "$tmp/h3" >/dev/null 2>&1; rc=$?
[ $rc = 3 ] && ! grep -q 'rm -rf' "$tmp/h3/index.html" && grep -q 'refused' "$tmp/h3/MISSING" && ok "hostile file name: refused, counts as missing, not in the page" || bad "hostile file name: status $rc"
jq '(.assets[] | select(.name | endswith(".deb")) | .browser_download_url) = "https://evil.example/x.deb"' "$here/release-full.json" > "$tmp/h4.json"
"$repo/packaging/site/install/build.sh" "$tmp/h4.json" "$tmp/h4" >/dev/null 2>&1; rc=$?
[ $rc = 3 ] && ! grep -q 'evil.example' "$tmp/h4/index.html" && ok "foreign address: refused, not in the page" || bad "foreign address: status $rc"
echo; [ $fail = 0 ] && echo "RESULT: PASS" || echo "RESULT: FAIL"; exit $fail
