#!/bin/bash
# What the front page and the install page have in common; build.sh and install/build.sh read this file.
# Needs REPO and SITE (install/config.env) and, for site_bar, tag.
esc() { sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'; }
code() { printf '<pre tabindex="0" role="group" aria-label="%s"><code>%s</code></pre>\n' "${1:-commands to copy}" "$(esc)"; }

# release_head JSON: sets tag, version, rawdate and date, or ends with status 2. Tag and date are checked
# against a strict pattern, so nothing from the answer gets into a page unchecked.
release_head() {
    tag=$(jq -er .tag_name "$1"); version=${tag#v}
    rawdate=$(jq -er .published_at "$1"); date=${rawdate%%T*}
    [[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$ ]] || { echo "site: refused, the tag '$tag' is not of the form v1.2.3 or v1.2.3-rc1" >&2; exit 2; }
    [[ $rawdate =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$ ]] || { echo "site: refused, the date is not of the form YYYY-MM-DDTHH:MM:SSZ" >&2; exit 2; }
}

# page_head TITLE DESCRIPTION PATH SCRIPT-SOURCE: from the doctype to </head>; PATH is the page's own ("/install/")
page_head() {
    cat <<HTML
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; script-src $4; base-uri 'none'; form-action 'none'">
<meta name="color-scheme" content="light dark">
<title>$1</title>
<meta name="description" content="$2">
<link rel="canonical" href="$SITE$3">
<meta property="og:type" content="website">
<meta property="og:site_name" content="chiltuipa">
<meta property="og:title" content="$1">
<meta property="og:description" content="$2">
<meta property="og:url" content="$SITE$3">
<meta property="og:image" content="$SITE/preview.jpg">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="chiltuipa, a music player for your terminal: its home page with shelves of album covers.">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="icon.png">
<style>
$(cat "$site/style.css")
</style>
</head>
HTML
}

# app_data DESCRIPTION SCREENSHOT: what the site shows about the program, as data for search engines (schema.org), from the values
# release_head has checked. A system whose file the release lacks is not named. The browser never runs a script of
# type application/ld+json, so the page's policy stays script-src 'none'. No "<" can end the element early.
app_data() {
    local systems="Linux"
    grep -q '^macos' "$out/MISSING" 2>/dev/null || systems+=", macOS"
    grep -q '^windows' "$out/MISSING" 2>/dev/null || systems+=", Windows"
    echo '<script type="application/ld+json">'
    jq -n --arg site "$SITE" --arg source "https://github.com/$REPO" --arg tag "$tag" --arg version "$version" --arg date "$date" --arg systems "$systems" --arg description "$1" --arg screenshot "$2" '{
        "@context": "https://schema.org", "@type": "SoftwareApplication",
        name: "chiltuipa", description: $description, url: ($site + "/"),
        applicationCategory: "MultimediaApplication", operatingSystem: $systems,
        softwareVersion: $version, datePublished: $date, license: ($source + "/blob/" + $tag + "/LICENSE"),
        offers: {"@type": "Offer", price: "0", priceCurrency: "USD"},
        image: ($site + "/preview.jpg"), screenshot: ($site + "/" + $screenshot),
        downloadUrl: ($site + "/install/"), sameAs: $source
    }' | sed 's/</\\u003c/g'
    echo '</script>'
}

# site_bar HOME INSTALL CURRENT: the header of both pages; HOME and INSTALL are relative addresses
site_bar() {
    local here=""
    [ "$3" = install ] && here=' aria-current="page"'
    cat <<HTML
<header class="bar">
<a class="home" href="$1"><img src="icon.png" width="36" height="36" alt="">chiltuipa</a>
<nav aria-label="Site"><ul>
<li><a href="$2"$here>Install</a></li>
<li><a href="https://github.com/$REPO/blob/$tag/docs/guide.md">Guide</a></li>
<li><a href="https://github.com/$REPO/releases/tag/$tag">Release notes</a></li>
<li><a href="https://github.com/$REPO">Source</a></li>
<li><a href="https://github.com/$REPO/issues">Issues</a></li>
</ul></nav>
</header>
HTML
}
