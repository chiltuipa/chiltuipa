#!/bin/bash
# Builds and tests chiltuipa against another Chilpa commit than the pinned one, in a scratch
# copy of the repository (nothing is committed). Chilpa is only cloned by git, read-only.
# Usage: chilpa-watch.sh release|main
# Writes result/<variant>.env (TAG, REV, PINNED, STATUS, FORCED) and result/<variant>.log
# for the report job. STATUS is pass, fail (Chilpa's commit breaks us), unchanged (the
# commit is the pin, nothing to learn) or error (a network or registry failure, not a break).
set -euo pipefail

variant=${1:?release or main}
url=$(grep -m1 -oE 'https://github.com/[^"]+/chilpa' Cargo.toml)
old=$(grep -m1 -oE 'chilpa", rev = "[0-9a-f]+"' Cargo.toml | grep -oE '[0-9a-f]{7,40}')

case "$variant" in
  release)
    tag=$(git ls-remote --tags --refs "$url" | sed -E 's|.*refs/tags/||' | grep -E '^v?[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n1)
    # The tags are annotated: ^{} is the commit, without it the tag object.
    rev=$(git ls-remote "$url" "refs/tags/${tag}^{}" | cut -f1)
    ;;
  main)
    tag=main
    rev=$(git ls-remote "$url" HEAD | cut -f1)
    ;;
  *) echo "unknown variant $variant" >&2; exit 2 ;;
esac
[[ "$rev" =~ ^[0-9a-f]{40}$ ]] || { echo "no commit found for $variant" >&2; exit 2; }
echo "Chilpa $variant: $tag at $rev (pinned: $old)"

mkdir -p result
forced=${FORCE_FAIL:-false}
{ echo "REV=${rev:0:12}"; echo "TAG=$tag"; echo "PINNED=$old"; echo "FORCED=$forced"; } > "result/$variant.env"
finish() {
  echo "STATUS=$1" >> "result/$variant.env"
  echo "## Chilpa $variant ($tag, ${rev:0:12}): $1" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
  # The job result is the report job's input, not this job's verdict.
  exit 0
}

if [ "$forced" = true ]; then
  echo "forced failure (test of this workflow)" | tee "result/$variant.log"
  finish fail
fi

if [[ "$rev" == "$old"* ]]; then
  echo "the pinned commit: nothing newer to test" | tee "result/$variant.log"
  finish unchanged
fi

# The scratch copy: the pinned revision in every line of Cargo.toml that names it (the dependencies and the
# [patch.crates-io] lines) moves, the lock stays as it is and cargo updates what it must.
scratch=$(mktemp -d)
lines=$(grep -c "rev = \"${old}\"" Cargo.toml || true)
git ls-files -z | xargs -0r cp --parents -t "$scratch"
sed -i -E "s/rev = \"${old}\"/rev = \"${rev}\"/g" "$scratch/Cargo.toml"
moved=$(grep -c "rev = \"${rev}\"" "$scratch/Cargo.toml" || true)
echo "rev lines moved: $moved"
if [ "$lines" -lt 6 ] || [ "$moved" -ne "$lines" ]; then
  echo "expected $lines rev lines to move (six or more), $moved did: Cargo.toml changed shape, fix this script" | tee "result/$variant.log"
  finish error
fi


# No --locked: the pin moved, so the lock has to move with it. The fetch first, so that a
# network or registry failure is not reported as a break of Chilpa.
if ! (cd "$scratch" && cargo fetch 2>&1) | tee "result/$variant.fetch.txt"; then
  # Whole error lines of cargo and git about the network (not words that a crate name or a
  # version could hold).
  if grep -qE '^(error|warning): .*(spurious network error|network failure|Could not resolve host|Couldn.t connect to server|Operation timed out|SSL (connect|peer|certificate)|Connection (reset|refused|timed out)|failed to get successful HTTP response.* 5[0-9][0-9])' "result/$variant.fetch.txt"; then
    echo "network failure while fetching, not a break" | tee "result/$variant.log"
    finish error
  fi
  tail -n 40 "result/$variant.fetch.txt" > "result/$variant.log"
  finish fail
fi
if (cd "$scratch" && cargo test 2>&1) | tee "result/$variant.full.txt"; then status=pass; else status=fail; fi
# The part that explains a failure: the errors, then the end of the output.
{ grep -E -A6 '^(error|failures:|---- )' "result/$variant.full.txt" | head -n 60; echo '...'; tail -n 25 "result/$variant.full.txt"; } > "result/$variant.log" || true
finish "$status"
