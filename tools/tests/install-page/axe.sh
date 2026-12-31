#!/bin/bash
# WCAG 2.1 AA by axe (through pa11y) for each page given, in light and in dark.
#   tools/tests/install-page/axe.sh PAGE.html...
# Needs npx and Chrome (CHROME, default /usr/bin/google-chrome).
set -uo pipefail
export PUPPETEER_SKIP_DOWNLOAD=1
conf=$(mktemp --suffix=.json); trap 'rm -f "$conf"' EXIT
fail=0
[ $# -gt 0 ] || { echo "usage: axe.sh PAGE.html..." >&2; exit 2; }
for page in "$@"; do
    page=$(realpath "$page")
    for scheme in 0 1; do      # 0 dark, 1 light
        printf '{"runners":["axe"],"standard":"WCAG2AA","chromeLaunchConfig":{"executablePath":"%s","args":["--no-sandbox","--headless=new","--blink-settings=preferredColorScheme=%s"]}}' "${CHROME:-/usr/bin/google-chrome}" "$scheme" > "$conf"
        echo "axe: ${page##*/} of ${page%/*}, scheme $scheme"
        npx --yes pa11y@9.1.1 --config "$conf" "file://$page" || fail=1
    done
done
exit $fail
