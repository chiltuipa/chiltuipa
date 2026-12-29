#!/bin/bash
# Decide whether the nightly beta workflow should publish a new build of main.
#
# Checks:
#   1. HEAD_SHA is a 40-character hex commit id.
#   2. Unless FORCE=true, if the existing `beta` pre-release already targets HEAD_SHA,
#      do nothing (exit 0, publish=false).
#   3. Require at least one successful `ci.yml` push run on `main` for HEAD_SHA.
#      If none exists, fail (exit 1) so the run is red and the previous beta stays untouched.
#
# Environment:
#   GITHUB_REPOSITORY  owner/repo
#   HEAD_SHA           40-hex commit id of main to evaluate
#   FORCE              "true" to publish even when beta already points to HEAD_SHA (default: false)
#   GITHUB_OUTPUT      optional path to append `publish=true|false` and `reason=...`
#   GH_API_BIN         optional override for `gh` (used by offline unit tests)
set -euo pipefail

repo=${GITHUB_REPOSITORY:-}
sha=${HEAD_SHA:-}
force=${FORCE:-false}
gh_bin=${GH_API_BIN:-gh}

emit() {
    if [ -n "${GITHUB_OUTPUT:-}" ]; then
        printf '%s=%s\n' "$1" "$2" >> "$GITHUB_OUTPUT"
    fi
}

[ -n "$repo" ] || { echo "::error::GITHUB_REPOSITORY is not set"; exit 1; }
case "$sha" in
    *[!0-9a-f]*|"") echo "::error::HEAD_SHA is not a commit id: $sha"; exit 1 ;;
esac
[ "${#sha}" = 40 ] || { echo "::error::HEAD_SHA is not a 40-hex commit id: $sha"; exit 1; }

# Check what commit the current `beta` tag points to (if it exists).
# Reading the tag ref directly is reliable even when a release is updated in place
# (unlike `target_commitish`, which GitHub ignores once the tag already exists).
current_sha=""
if ref_info=$("$gh_bin" api "repos/$repo/git/ref/tags/beta" --jq '"\(.object.type) \(.object.sha)"' 2>/dev/null); then
    ref_type=${ref_info%% *}
    ref_sha=${ref_info#* }
    if [ "$ref_type" = "tag" ]; then
        current_sha=$("$gh_bin" api "repos/$repo/git/tags/$ref_sha" --jq '.object.sha // ""' 2>/dev/null || true)
    else
        current_sha=$ref_sha
    fi
fi

if [ "$force" != "true" ] && [ -n "$current_sha" ] && [ "$current_sha" = "$sha" ]; then
    echo "beta already points to $sha; main has not changed, nothing to publish."
    emit publish false
    emit reason unchanged
    exit 0
fi

# Require a green ci.yml push run on main for this exact commit.
passed=$("$gh_bin" api "repos/$repo/actions/workflows/ci.yml/runs?head_sha=$sha&event=push&branch=main&status=success" --jq '.total_count')
case "$passed" in
    *[!0-9]*|"") echo "::error::unexpected response checking ci.yml runs for $sha: $passed"; exit 1 ;;
esac

if [ "$passed" -eq 0 ]; then
    echo "::error::ci.yml has not passed on main for $sha; nothing published and previous beta left untouched."
    emit publish false
    emit reason ci-not-green
    exit 1
fi

echo "main commit $sha is green ($passed successful ci.yml run(s)) and newer than beta (${current_sha:-none}); ready to publish."
emit publish true
emit reason ready
