#!/bin/bash
# Test of packaging/site/build.sh (front page) and packaging/site/install/build.sh against stored answers of GitHub's release API.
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
# nothing is piped into a shell, nothing comes from elsewhere (the page's own canonical address is a name, nothing is loaded from it)
loads() { grep -E '<(script|link|img|iframe)' "$1" | grep -vE '^<link rel="canonical" href="https://chiltuipa\.com/[a-z/]*">$'; }
grep -Eq '\|[[:space:]]*(sudo[[:space:]]+)?(ba|z|da)?sh\b' "$page" && bad "a pipe into a shell" || ok "no pipe into a shell"
grep -Eq '(src|href)="https?://[^"]*"' <(loads "$page") && bad "a script, style, font or image from elsewhere" || ok "nothing loaded from elsewhere"
grep -q '<script src' "$page" && bad "external script" || ok "the only script is inline"
grep -qi 'cookie\|analytics' <(grep -v 'No cookies' "$page") && bad "cookie or analytics" || ok "no cookies, no analytics"
grep -q 'lang="en"' "$page" && grep -q 'prefers-color-scheme: dark' "$page" && ok "language and dark mode" || bad "language or dark mode"
# no version stands in the source
if grep -rEn '[0-9]+\.[0-9]+\.[0-9]+' "$repo/packaging/site/install/build.sh" "$repo/packaging/site/install/config.env" "$repo"/packaging/site/{build.sh,parts.sh,news.jq,style.css,preview.html} | grep -v 'WCAG\|v1\.2\.3\|1\.1\|0\.3\.50\|glibc' | grep -q .; then bad "a version number stands in the source"; else ok "no version number in the source"; fi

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

# 5. the checksums are folded away, and what opens them is a <summary> (keyboard and screen reader)
[ "$(grep -c '<details class="sum"><summary>Checksum of ' "$page")" = "$(grep -c 'SHA-256 <code>' "$page")" ] && grep -q '<details class="sum">' "$page" && ok "every checksum is folded under a summary" || bad "a checksum is not folded"

# 6. the front page: made with the install page, everything it shows is there, nothing from elsewhere, no script
site() { "$repo/packaging/site/build.sh" "$1" "$2" >/dev/null 2>&1; }
site "$here/release-full.json" "$tmp/site"; rc=$?
front=$tmp/site/index.html
[ $rc = 0 ] && [ -s "$front" ] && cmp -s "$tmp/site/install/index.html" "$page" && ok "site: status 0, front page and the same install page" || bad "site: status $rc"
lost=""; for f in $(grep -o ' src="[^"]*"' "$front" | cut -d'"' -f2) preview.jpg install/icon.png; do [ -s "$tmp/site/$f" ] || lost="$lost $f"; done
[ -z "$lost" ] && ok "front page: every picture is in the site" || bad "front page: missing$lost"
grep '<img' "$front" | grep -vq ' alt="' && bad "front page: a picture without alt" || ok "front page: every picture has alt"
scripts() { grep -i '<script' "$1" | grep -vx '<script type="application/ld+json">'; }
[ -n "$(scripts "$front")" ] && bad "front page: a script" || ok "front page: no script but the data for search engines, which no browser runs"
grep -qF "script-src 'none';" "$front" && ok "front page: its policy allows no script" || bad "front page: its policy allows scripts"
grep -Eq '(src|href)="https?://[^"]*"' <(loads "$front") && bad "front page: something loads from elsewhere" || ok "front page: nothing loaded from elsewhere"
grep -q 'href="install/">Install</a>' "$front" && grep -q "What is new in ${tag#v}<" "$front" && grep -q "Released $date" "$front" && ok "front page: install link, version and date" || bad "front page: install link, version or date"
lines() { sed -n '/<ul class="news">/,/<\/ul>/p' "$1" | grep -c '<li>'; }
n=$(lines "$front"); [ "$n" -ge 3 ] && [ "$n" -le 5 ] && ok "front page: $n lines of what is new" || bad "front page: $n lines of what is new, wanted 3 to 5"
site "$tmp/nomac.json" "$tmp/site2"; rc=$?
[ $rc = 3 ] && [ -s "$tmp/site2/MISSING" ] && [ ! -e "$tmp/site2/install/MISSING" ] && [ -s "$tmp/site2/index.html" ] && ! grep -q 'brew install' "$tmp/site2/index.html" && ok "front page without the macOS file: status 3, written, no Homebrew line" || bad "front page without the macOS file: status $rc"
site "$tmp/h1.json" "$tmp/site3"; rc=$?
[ $rc = 2 ] && [ ! -e "$tmp/site3/index.html" ] && ok "front page, hostile tag: refused" || bad "front page, hostile tag: status $rc"
# the text of the release: markup is escaped, a link keeps its words only, what stands after the part on news is left out
jq '.body = "Intro\r\n\r\n## What changed\r\n\r\n**A <b>** ([#1](https://x.example/1))\r\n\r\n- One <script>alert(1)</script> `a<b` and [words](https://evil.example/). Second sentence.\r\n- Two.\r\n- Three\r\n\r\n## Install\r\n\r\n- not news"' "$here/release-full.json" > "$tmp/body.json"
site "$tmp/body.json" "$tmp/site4"; rc=$?; f4=$tmp/site4/index.html
[ $rc = 0 ] && grep -qF '<li><strong>A &lt;b&gt;:</strong> One &lt;script&gt;alert(1)&lt;/script&gt; <code>a&lt;b</code> and words.</li>' "$f4" && [ "$(lines "$f4")" = 3 ] && [ -z "$(scripts "$f4")" ] && ! grep -q 'evil.example\|not news\|Second sentence' "$f4" && ok "news: escaped, no address, only its own part" || bad "news: status $rc, or the text of the release is not cleaned"
jq '.body = null' "$here/release-full.json" > "$tmp/nobody.json"
site "$tmp/nobody.json" "$tmp/site5"; rc=$?
[ $rc = 0 ] && [ "$(lines "$tmp/site5/index.html")" = 0 ] && grep -q 'All of it in the release notes' "$tmp/site5/index.html" && ok "a release without a text: the link to its notes stays" || bad "a release without a text: status $rc"

# 6b. for search engines: robots.txt, site map, canonical addresses, title, favicon, and data that says what the page shows
made=$tmp/site
printf 'User-agent: *\nAllow: /\n\nSitemap: https://chiltuipa.com/sitemap.xml\n' | cmp -s - "$made/robots.txt" && ok "robots.txt allows everything and names the site map" || bad "robots.txt"
urls=$(grep -o '<loc>[^<]*</loc><lastmod>[^<]*</lastmod>' "$made/sitemap.xml")
[ "$urls" = "$(printf '<loc>https://chiltuipa.com%s</loc><lastmod>'"$date"'</lastmod>\n' / /install/)" ] && ok "site map: both pages with the date of the release" || bad "site map: $urls"
canon() { grep -o '<link rel="canonical" href="[^"]*">' "$1"; }
[ "$(canon "$front")" = '<link rel="canonical" href="https://chiltuipa.com/">' ] && [ "$(canon "$page")" = '<link rel="canonical" href="https://chiltuipa.com/install/">' ] && ok "each page names its own address, once" || bad "canonical address"
grep -qF '<title>chiltuipa: terminal music player with album covers for Linux, macOS and Windows</title>' "$front" && ok "front page: title" || bad "front page: title"
[ "$(od -An -tx1 -N6 "$made/favicon.ico" | tr -d ' \n')" = 000001000300 ] && ok "favicon.ico: an icon file with three sizes" || bad "favicon.ico"
data() { sed -n '/<script type="application\/ld+json">/,/<\/script>/p' "$1" | sed '1d;$d'; }
data "$front" | jq -e --arg v "${tag#v}" --arg d "$date" --arg t "$tag" '."@type" == "SoftwareApplication" and .name == "chiltuipa" and .softwareVersion == $v and .datePublished == $d
    and .operatingSystem == "Linux, macOS, Windows" and .offers.price == "0" and .license == "https://github.com/chiltuipa/chiltuipa/blob/\($t)/LICENSE" and .downloadUrl == "https://chiltuipa.com/install/"
    and .sameAs == "https://github.com/chiltuipa/chiltuipa" and (has("aggregateRating") or has("review") | not)' >/dev/null && ok "data for search engines: name, systems, version, date, licence, price, download and source; no ratings" || bad "data for search engines"
lost=""; for f in $(data "$front" | jq -r '.image, .screenshot'); do [ -s "$made/${f#https://chiltuipa.com/}" ] || lost="$lost $f"; done
[ -z "$lost" ] && ok "data for search engines: its pictures are in the site" || bad "data for search engines: missing$lost"
[ "$(data "$front" | jq -r .description)" = "$(sed -n 's/^<meta name="description" content="\(.*\)">$/\1/p' "$front")" ] && ok "the description is the same in both places" || bad "two descriptions"
[ "$(data "$tmp/site2/index.html" | jq -r .operatingSystem)" = "Linux, Windows" ] && ok "a release without the macOS file: the data does not name macOS" || bad "a release without the macOS file: the data names it"
( . "$repo/packaging/site/install/config.env"; . "$repo/packaging/site/parts.sh"; out=$tmp; tag=v1.2.3; version='</script><b>"'; date=x; app_data 'a</script>b' x.webp ) > "$tmp/data.html"
[ "$(grep -c '</script>' "$tmp/data.html")" = 1 ] && [ "$(data "$tmp/data.html" | jq -r .softwareVersion)" = '</script><b>"' ] && ok "data for search engines: a value cannot end the element" || bad "data for search engines: not escaped"
part=$(sed -n '/<h2 id="plays">/,/<h2 id="get">/p' "$front"); lost=""
for w in FLAC WAV DSD Navidrome Jellyfin; do grep -q "$w" <<< "$part" && grep -q "$w" "$repo/docs/guide.md" || lost="$lost $w"; done
[ -z "$lost" ] && ok "what it plays: named on the front page and in the guide" || bad "what it plays: not on the front page or not in the guide:$lost"

# 7. WCAG 2.1 AA on both pages, light and dark (on GitHub's machines, which have a browser)
if [ -n "${GITHUB_ACTIONS:-}" ]; then
    "$here/axe.sh" "$front" "$tmp/site/install/index.html" && ok "axe: both pages, light and dark" || bad "axe"
else echo "NOT RUN: axe (tools/tests/install-page/axe.sh PAGE..., needs npx and Chrome)"; fi
echo; [ $fail = 0 ] && echo "RESULT: PASS" || echo "RESULT: FAIL"; exit $fail
