#!/bin/bash
# Makes the install page from the answer of GitHub's API for a release.
#   packaging/site/install/build.sh RELEASE.json OUTPUT-FOLDER
# RELEASE.json is `gh api repos/OWNER/REPO/releases/latest`. Version, date, file names, sizes and checksums
# all come from it; nothing about a version is in this folder. A file that the release lacks drops the
# line of its block (the block says the file is missing) and the script ends with status 3 AFTER writing
# the page, so the workflow can publish what is there and still turn red. Needs bash and jq.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
json=${1:?release.json}; out=${2:?output folder}
. "$here/config.env"
mkdir -p "$out"
tag=$(jq -er .tag_name "$json"); version=${tag#v}
rawdate=$(jq -er .published_at "$json"); date=${rawdate%%T*}
# Everything from the answer is checked against a strict pattern before it is used; one that does not match is
# refused (tag and date: no page at all, status 2; a file: it counts as missing). Nothing from the answer is
# written into the page unchecked, and the lines to copy are escaped as well.
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$ ]] || { echo "install page: refused, the tag '$tag' is not of the form v1.2.3 or v1.2.3-rc1" >&2; exit 2; }
[[ $rawdate =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$ ]] || { echo "install page: refused, the date is not of the form YYYY-MM-DDTHH:MM:SSZ" >&2; exit 2; }
missing=()

# asset KEY REGEX: sets a_name a_size a_sha a_url, returns 1 when the release has no such file
asset() {
    local row
    row=$(jq -r --arg re "$2" '[.assets[] | select(.name | test($re))][0] // empty | [.name, .size, (.digest // "-"), .browser_download_url] | @tsv' "$json")
    if [ -z "$row" ]; then missing+=("$1"); a_name=; return 1; fi
    IFS=$'\t' read -r a_name a_size a_sha a_url <<< "$row"
    a_sha=${a_sha#sha256:}
    if ! [[ $a_name =~ ^[A-Za-z0-9._+-]+$ && $a_size =~ ^[0-9]+$ && $a_url == "https://github.com/$REPO/releases/download/$tag/$a_name" ]]; then
        missing+=("$1 (refused: name, size or address does not match the pattern)"); a_name=; return 1
    fi
    if ! [[ $a_sha =~ ^[0-9a-f]{64}$ ]]; then missing+=("$1 (no checksum)"); a_name=; return 1; fi
    a_mb=$(awk -v s="$a_size" 'BEGIN { printf "%.1f", s/1048576 }')
    return 0
}
esc() { sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'; }
# block ID TITLE: starts a block of one system; endblock closes it
block() { printf '<details open id="%s" data-system="%s">\n<summary>%s</summary>\n' "$1" "$1" "$2"; }
endblock() { printf '</details>\n'; }
code() { printf '<pre tabindex="0" role="region" aria-label="commands to copy"><code>%s</code></pre>\n' "$(esc)"; }
gone() { printf '<p class="warn">This file is not on the latest release (%s). Use another block, or the <a href="https://github.com/%s/releases/latest">release page</a>.</p>\n' "$1" "$REPO"; }
fileinfo() { printf '<p class="meta">%s, %s MB, SHA-256 <code>%s</code></p>\n' "$a_name" "$a_mb" "$a_sha"; }
# download NAME: the commands that fetch a file and check it (no pipe into a shell)
download() { printf 'curl -fLO %s\necho "%s  %s" | sha256sum -c -\n' "$a_url" "$a_sha" "$a_name"; }

{
cat <<HTML
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="color-scheme" content="light dark">
<title>Install chiltuipa $version</title>
<meta name="description" content="chiltuipa, a terminal interface for the Chilpa music player: install it on Fedora, Debian, Ubuntu, Arch, openSUSE, RHEL, any Linux, macOS and Windows.">
<link rel="icon" href="icon.png">
<style>
$(cat "$here/style.css")
</style>
</head>
<body>
<header>
<img src="icon.png" width="64" height="64" alt="">
<div><h1>chiltuipa</h1>
<p>A terminal interface for the Chilpa music player: your library, search, queue and playback with the keyboard, in any terminal.</p></div>
</header>
<main>
<p class="version">Version <strong>$version</strong>, released $date. Linux (x86_64), macOS (Apple silicon) and Windows 11. <a href="https://github.com/$REPO/releases/tag/$tag">Release notes</a></p>
<img class="shot" src="chiltuipa.webp" width="1000" alt="The home page of chiltuipa in a terminal: shelves of album covers for Discover, Recently played and Recently added, and the player line at the bottom.">

<h2 id="system">Your system</h2>
<p>Pick your system. Each block has the lines to copy. Fedora and macOS get chiltuipa from a package source (COPR, Homebrew), which checks what it downloads; the other lines download the file, check its checksum, and install it with your system's own tool. Nothing is piped into a shell.</p>
HTML

# Each system gets its own, native package first. AppImage, Flatpak and the archive are in one closed block at the end.
# one file: native KEY REGEX LINES-AFTER-DOWNLOAD (the file name is a_name; %s in LINES is replaced by it)
native() { # key regex install-command-format
    if asset "$1" "$2"; then { download; printf "$3\n" "$a_name"; } | code; fileinfo; else gone "$1"; fi
}

block fedora "Fedora"
printf '<p>Tested on Fedora 44 and 45. The COPR repository follows every release, so <code>sudo dnf update</code> keeps chiltuipa current.</p>\n'
printf 'sudo dnf copr enable %s\nsudo dnf install chiltuipa\n' "$COPR" | code
printf '<p>Or the file from this release, for Fedora 45 (the COPR has the builds for Fedora 44 and 45). The rpm adds the package source, so that updates come with your system'"'"'s; <code>sudo dnf copr disable %s</code> switches it off.</p>\n' "$COPR"
native rpmfedora '^chiltuipa-[0-9][0-9.~-]*-1\.x86_64\.rpm$' 'sudo dnf install ./%s'
endblock

block debian "Debian, Ubuntu, Linux Mint"
printf '<p>Tested on Debian 12, Debian 13, Ubuntu 24.04 and Linux Mint 22 (in the container image of each). Debian 12 and newer, Ubuntu 24.04 and newer, Mint 22 and newer:</p>\n'
native deb '^chiltuipa_[0-9][0-9.~+-]*_amd64\.deb$' 'sudo apt install ./%s'
printf '<p>Ubuntu 22.04 and Linux Mint 21 have a PipeWire and an SQLite that are too old for that file (apt says so and installs nothing). This one brings its own, in a folder only chiltuipa uses, and replaces nothing of your system; those two libraries are updated with our releases, not with your system. Tested on Ubuntu 22.04 and Linux Mint 21 (in the container image of each).</p>\n'
native deb2204 '^chiltuipa_.*_ubuntu22\.04_amd64\.deb$' 'sudo apt install ./%s'
endblock

block rhel "RHEL, AlmaLinux, Rocky Linux"
printf '<p>Version 10: tested on AlmaLinux 10 and Rocky Linux 10. RHEL itself was not tested: AlmaLinux and Rocky are built from the same sources and stand in for it.</p>\n'
native rpmgeneric '^chiltuipa-.*\.generic\.x86_64\.rpm$' 'sudo dnf install ./%s'
printf '<p>Version 9 has an SQLite that is too old. This file brings its own, in a folder only chiltuipa uses, and replaces nothing of your system; that library is updated with our releases, not with your system. Tested on AlmaLinux 9 and Rocky Linux 9, not on RHEL itself.</p>\n'
native rpmrhel9 '^chiltuipa-.*\.rhel9\.x86_64\.rpm$' 'sudo dnf install ./%s'
endblock

block opensuse "openSUSE Leap and Tumbleweed"
printf '<p>Tested on Leap 15.6 and Tumbleweed.</p>\n'
native rpmgeneric '^chiltuipa-.*\.generic\.x86_64\.rpm$' 'sudo zypper install --allow-unsigned-rpm ./%s'
endblock

block arch "Arch Linux, Manjaro"
printf '<p>Tested on Arch Linux and Manjaro (in the container image of each).</p>\n'
if [ "$AUR" = 1 ]; then
    printf '<p>From the AUR (build from the release archive):</p>\n'
    printf 'yay -S chiltuipa-bin\n' | code
fi
native pacman '^chiltuipa-bin-.*-x86_64\.pkg\.tar\.zst$' 'sudo pacman -U ./%s'
endblock

block macos "macOS"
printf '<p>macOS 15 or newer on Apple silicon. Signed and notarised by Apple.</p>\n'
if asset macos '^chiltuipa-.*-macos-arm64\.tar\.gz$'; then
    # The tap's formula is made from this same file, so without it there is nothing to offer from Homebrew either.
    printf '<p>With <a href="https://brew.sh">Homebrew</a>, in Terminal:</p>\n'
    printf 'brew install chiltuipa/tap/chiltuipa\n' | code
    printf '<p>Homebrew follows each release within about an hour or two.</p>\n'
    printf '<p>Without Homebrew:</p>\n'
    { printf 'curl -fLO %s\necho "%s  %s" | shasum -a 256 -c -\ntar -xzf %s\nsudo mkdir -p /usr/local/bin\nsudo install -m 755 chiltuipa/chiltuipa /usr/local/bin/chiltuipa\n' "$a_url" "$a_sha" "$a_name" "$a_name"; } | code; fileinfo
    macos_update='<li>macOS with Homebrew: <code>brew update &amp;&amp; brew upgrade chiltuipa</code>; remove with <code>brew uninstall chiltuipa</code>. Without Homebrew: run the same lines with the newer file; remove with <code>sudo rm /usr/local/bin/chiltuipa</code>.</li>'
else gone "macOS"; macos_update='<li>macOS: remove with <code>sudo rm /usr/local/bin/chiltuipa</code>.</li>'; fi
endblock

block windows "Windows"
printf '<p>Windows 11 (x86_64), in Windows Terminal with PowerShell. Windows may warn about an unknown publisher: More info, Run anyway.</p>\n'
if asset windows '^chiltuipa-.*-windows-x86_64\.zip$'; then
    { printf 'curl.exe -fLO %s\n(Get-FileHash .\\%s).Hash -eq "%s"\ntar -xf %s\n.\\chiltuipa\\chiltuipa.exe\n' "$a_url" "$a_name" "$a_sha" "$a_name"; } | code; fileinfo
else gone "Windows"; fi
endblock

printf '<details id="lastresort" data-system="other">\n<summary>If nothing above fits</summary>\n'
printf '<p>These are the last resort: they work on most Linux systems, but they are not made for yours, and your system does not update them. Each one is closed; open the one you want.</p>\n'
printf '<details id="appimage"><summary>AppImage</summary>\n'
printf '<p>One file for any x86_64 Linux with glibc 2.34 or newer. It starts in the terminal you call it from. It uses your system'"'"'s sound libraries; SQLite, and a PipeWire client library and OpenSSL where yours are too old, are inside it and get security fixes only with our releases. Without FUSE, start it with <code>--appimage-extract-and-run</code>. It can update itself with AppImageUpdate.</p>\n'
if asset appimage '^chiltuipa-.*-x86_64\.AppImage$'; then
    { download; printf 'chmod +x %s\n./%s\n# without FUSE:\n./%s --appimage-extract-and-run\n' "$a_name" "$a_name" "$a_name"; } | code; fileinfo
else gone "AppImage"; fi
printf '</details>\n<details id="flatpak"><summary>Flatpak</summary>\n'
printf '<p>Any distribution with Flatpak. Not on Flathub yet, so you install the file.</p>\n'
if asset flatpak '^io\.github\.chiltuipa\.Chiltuipa-.*\.x86_64\.flatpak$'; then
    { download; printf 'flatpak install --user ./%s\nflatpak run io.github.chiltuipa.Chiltuipa\n' "$a_name"; } | code; fileinfo
else gone "Flatpak"; fi
printf '</details>\n<details id="archive"><summary>Archive (tar.gz)</summary>\n'
printf '<p>The program alone, for glibc 2.34 or newer. You install its libraries yourself (the list is in the <a href="https://github.com/%s/blob/main/docs/install.md#the-plain-archive">install notes</a>).</p>\n' "$REPO"
if asset tar '^chiltuipa-.*-x86_64-linux\.tar\.gz$'; then
    { download; printf 'tar -xzf %s\n./%s/chiltuipa\n' "$a_name" "${a_name%.tar.gz}"; } | code; fileinfo
else gone "archive"; fi
printf '</details>\n'
endblock

cat <<HTML
<h2 id="first">Four ways to begin</h2>
<p>After the install, four ways begin when there is no music yet. Chilpa does not have to be installed.</p>
<ol>
<li>Add a folder: <code>chiltuipa --add ~/Music</code> once (Flatpak: <code>flatpak run io.github.chiltuipa.Chiltuipa --add ~/Music</code>; Windows: <code>.\\chiltuipa\\chiltuipa.exe --add D:\\Music</code>), then <code>chiltuipa</code>. On the first page, <kbd>a</kbd> opens the folders.</li>
<li>Connect a music server: on the first page, <kbd>s</kbd> (or <code>:servers</code>).</li>
<li>Add a service or another plugin: on the first page, <kbd>p</kbd> (or <code>:plugins</code>).</li>
<li>Play a radio: on the first page, <kbd>r</kbd> (or <code>:radio</code>).</li>
</ol>
<p>Press <kbd>?</kbd> for the keys and <kbd>Enter</kbd> on a song to play it. Quit with <kbd>Ctrl</kbd>+<kbd>q</kbd>. Everything else is in the <a href="https://github.com/$REPO/blob/main/docs/guide.md">guide</a>.</p>

<h2 id="update">Update and remove</h2>
<ul>
<li>Fedora: <code>sudo dnf update</code>; remove with <code>sudo dnf remove chiltuipa</code>.</li>
<li>Debian, Ubuntu, Mint: install the newer file with <code>sudo apt install ./FILE</code>; remove with <code>sudo apt purge chiltuipa</code>.</li>
<li>AppImage: run AppImageUpdate on the file, or download the new one; remove by deleting the file.</li>
$macos_update
<li>Windows: unpack the newer file over the old folder; remove by deleting the folder.</li>
<li>Flatpak: install the newer file the same way; remove with <code>flatpak uninstall io.github.chiltuipa.Chiltuipa</code>.</li>
<li>Your library and settings are kept. The guide says how to <a href="https://github.com/$REPO/blob/main/docs/guide.md#remove-everything">remove everything</a>.</li>
</ul>

<h2 id="checksums">Checksums</h2>
<p>Each block shows the SHA-256 of its file, read from the release. All of them are also in the file <code>SHA256SUMS</code> on the <a href="https://github.com/$REPO/releases/tag/$tag">release page</a>.</p>
</main>
<footer><p>chiltuipa is an independent project, not part of Chilpa. <a href="https://github.com/$REPO">Source and issues</a>. No cookies, no tracking, no scripts or fonts from elsewhere.</p></footer>
<script>
(function () {
  var ua = navigator.userAgent.toLowerCase(), want = null;
  var map = [["windows","windows"],["mac os","macos"],["macintosh","macos"],["fedora","fedora"],["ubuntu","debian"],["debian","debian"],["mint","debian"],["arch","arch"],["manjaro","arch"],["suse","opensuse"],["rhel","rhel"],["alma","rhel"],["rocky","rhel"]];
  for (var i = 0; i < map.length; i++) { if (ua.indexOf(map[i][0]) >= 0) { want = map[i][1]; break; } }
  if (!want && ua.indexOf("linux") >= 0) { want = "other"; }
  if (!want) { return; }
  var blocks = document.querySelectorAll("details[data-system]");
  for (var j = 0; j < blocks.length; j++) { if (blocks[j].getAttribute("data-system") !== want) { blocks[j].removeAttribute("open"); } else { blocks[j].setAttribute("open", ""); } }
})();
</script>
</body>
</html>
HTML
} > "$out/index.html"

cp "$here/icon.png" "$here/chiltuipa.webp" "$out/"
touch "$out/.nojekyll"
if [ ${#missing[@]} -gt 0 ]; then
    printf '%s\n' "${missing[@]}" | sort -u > "$out/MISSING"
    echo "install page: the release $tag lacks: $(sort -u "$out/MISSING" | tr '\n' ' ')" >&2
    exit 3
fi
rm -f "$out/MISSING"
echo "install page for $tag written to $out/index.html"
