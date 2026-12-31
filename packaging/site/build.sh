#!/bin/bash
# Makes the whole site from the answer of GitHub's API for a release: the front page and, with install/build.sh,
# the install page.
#   packaging/site/build.sh RELEASE.json OUTPUT-FOLDER
# RELEASE.json is `gh api repos/OWNER/REPO/releases/latest`. The version, the date and "What is new" come from it;
# nothing about a version is in this folder. The pictures are those of docs/, under the same names. Status 3, as in
# install/build.sh: a file of the release is missing, the site is written all the same and OUTPUT-FOLDER/MISSING
# names the file. Needs bash and jq.
set -euo pipefail
site=$(cd "$(dirname "$0")" && pwd); docs=$(cd "$site/../../docs" && pwd)
json=${1:?release.json}; out=${2:?output folder}
. "$site/install/config.env"
. "$site/parts.sh"
release_head "$json"
status=0
"$site/install/build.sh" "$json" "$out/install" || status=$?
[ "$status" = 0 ] || [ "$status" = 3 ] || exit "$status"
rm -f "$out/MISSING" "$out/install/.nojekyll"
if [ "$status" = 3 ]; then mv "$out/install/MISSING" "$out/MISSING"; fi
news=$(jq -r -f "$site/news.jq" "$json")
about="Play your FLAC files, your Navidrome or Jellyfin server and internet radio in the terminal, with real album covers and vi keys. Free and open source."

{
page_head "chiltuipa: terminal music player with album covers for Linux, macOS and Windows" "$about" / "'none'"
echo '<body>'
app_data "$about" chiltuipa-kitty-home.webp
site_bar ./ install/ front
cat <<HTML
<main>
<div class="hero">
<img src="icon.png" width="96" height="96" alt="The icon of chiltuipa: a prompt sign and a wasp made of level bars.">
<h1>chiltuipa</h1>
<p class="lead">A music player for your terminal, and headless: your library, your music servers and your plugins, with vi keys and real album covers.</p>
<p class="buttons"><a class="button" href="install/">Install</a> <a class="button second" href="https://github.com/$REPO/blob/$tag/docs/guide.md">Guide</a></p>
</div>
<figure>
<img class="shot" src="chiltuipa-kitty-home.webp" width="1877" height="1334" alt="The home page of chiltuipa in a terminal: three shelves of album covers named Discover, Recently played and Recently added, each cover with title and artist, and the player bar at the bottom.">
<figcaption>The home page in the kitty terminal, with <code>:theme red</code>.</figcaption>
</figure>

<h2 id="what">What it does</h2>
<div class="wide">
<div class="text"><h3>One search for your music</h3>
<p>Your own library, your music servers and streaming services through plugins, together. The best result comes first, and each one shows where it comes from.</p>
<p><code>:plugins</code> installs a plugin, shows what it asks for, and signs you in, all in the terminal.</p></div>
<img class="shot" src="chiltuipa-kitty-search.webp" width="1793" height="1321" loading="lazy" alt="A search for the word blue: artists, songs with format and length, and albums in one list, and the large cover of the chosen song on the right.">
</div>
<div class="wide turn">
<div class="text"><h3>Covers, and Discover</h3>
<p>The home page has shelves of covers: Discover, what you played, what you added. An album opens with its cover beside the songs.</p>
<p>Covers are shown as pictures in terminals with kitty graphics or sixel, and as coloured blocks in others.</p></div>
<img class="shot" src="chiltuipa-kitty.webp" width="1793" height="1321" loading="lazy" alt="An album page: fourteen songs with format and length on the left, the large cover on the right, and the player bar with the song that plays.">
</div>
<div class="wide">
<div class="text"><h3>Song Swarm</h3>
<p>Press <kbd>R</kbd> on a song and get 25 songs of your library that fit it, each with the reason. An artist you block is never heard.</p></div>
<img class="shot" src="chiltuipa-kitty-swarm.webp" width="1793" height="1321" loading="lazy" alt="A Song Swarm: the song it started from and 24 more hip hop songs, each with the reason it fits, and the large cover of the chosen song on the right.">
</div>
<div class="cards">
<div class="card"><h3>The music plays on</h3><p>On Linux, <code>:q</code> closes the window and the music goes on in the background. <code>chiltuipa</code> opens it again, with the song, the queue and the position.</p></div>
<div class="card"><h3>Keyboard, mouse, screen reader</h3><p>Everything works from the keyboard alone, with vi keys, and without colour. The mouse works too, and so does a screen reader (tested with Orca).</p></div>
<div class="card"><h3>Sound</h3><p>A track is sent on unchanged where the output supports it, and the outputs page marks those outputs <code>bit-perfect</code>.</p></div>
<div class="card"><h3>Internet radio</h3><p><code>:radio</code> plays a station, finds others by name, country and kind, and keeps the ones you save.</p></div>
<div class="card"><h3>And the rest</h3><p>Playlists, ratings, lyrics and a sleep timer.</p></div>
</div>

<h2 id="plays">What it plays, and from where</h2>
<div class="cards">
<div class="card"><h3>Your files</h3><p>FLAC, WAV and DSD (DSF) from the folders you add.</p></div>
<div class="card"><h3>Your music server</h3><p>Navidrome and Jellyfin. <code>:servers</code> adds a server, and its albums stand in the library next to your files.</p></div>
<div class="card"><h3>Streaming services</h3><p>Through <a href="https://github.com/$REPO/blob/$tag/docs/guide.md#plugins">Chilpa's plugins</a>: the catalog in <code>:plugins</code> shows which services there are.</p></div>
<div class="card"><h3>Radio stations</h3><p>Internet radio in AAC, Ogg Vorbis, Opus and FLAC, with the title of the song when the station sends it.</p></div>
</div>

<h2 id="get">Install</h2>
<div class="cards">
<div class="card"><h3>Fedora</h3>
HTML
printf 'sudo dnf copr enable %s\nsudo dnf install chiltuipa\n' "$COPR" | code "commands for Fedora"
echo '</div>'
# As on the install page: Homebrew's formula is made from the macOS file, so without it there is no line to offer.
if ! grep -q '^macos' "$out/MISSING" 2>/dev/null; then
    printf '<div class="card"><h3>macOS</h3>\n'
    printf 'brew install chiltuipa/tap/chiltuipa\n' | code "command for macOS"
    printf '<p>macOS 15 or newer on Apple silicon.</p></div>\n'
fi
cat <<HTML
</div>
<p>Debian, Ubuntu, Linux Mint, RHEL, AlmaLinux, Rocky Linux, openSUSE, Arch Linux, Manjaro, Windows 11 and any other Linux: the lines for each are on the <a href="install/">install page</a>.</p>

<h2 id="new">What is new in $version</h2>
HTML
if [ -n "$news" ]; then printf '<ul class="news">\n%s\n</ul>\n' "$news"; fi
cat <<HTML
<p>Released $date. <a href="https://github.com/$REPO/releases/tag/$tag">All of it in the release notes</a>.</p>

<h2 id="chilpa">chiltuipa and Chilpa</h2>
<p>chiltuipa runs on its own and nothing else has to be installed; if <a href="https://github.com/vicrodh/chilpa">Chilpa</a>, whose sound engine it uses, is installed, your library and settings are already there.</p>
</main>
<footer><p>chiltuipa is an independent project, not part of Chilpa. MIT licence. No cookies, no tracking, no scripts or fonts from elsewhere.</p></footer>
</body>
</html>
HTML
} > "$out/index.html"

cp "$docs/chiltuipa-kitty-home.webp" "$docs/chiltuipa-kitty-search.webp" "$docs/chiltuipa-kitty.webp" "$docs/chiltuipa-kitty-swarm.webp" "$site/install/icon.png" "$site/preview.jpg" "$out/"
touch "$out/.nojekyll"
# For search engines: every page may be read, and the site map names both with the day of the release they show.
cp "$site/favicon.ico" "$out/"
printf 'User-agent: *\nAllow: /\n\nSitemap: %s/sitemap.xml\n' "$SITE" > "$out/robots.txt"
{
echo '<?xml version="1.0" encoding="UTF-8"?>'
echo '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'
printf "<url><loc>$SITE%s</loc><lastmod>$date</lastmod></url>\n" / /install/
echo '</urlset>'
} > "$out/sitemap.xml"
echo "site for $tag written to $out"
exit "$status"
