#!/bin/bash
# lost-texts.sh CHILPA_DIR : the texts (msgid) of Chilpa's own catalogs that are in HEAD but no longer in the working tree.
# Prints each one and exits 1 if there is any; exits 0 otherwise. By the set of texts, not by diff lines: git diff -U0
# pairs a text with its neighbour when ours are inserted before it ("Player" after "Played together") and then shows a
# text that only moved as removed. A catalog that is gone loses every text. Single-line msgids only.
# The catalogs are those of HEAD (ls-tree), not of the index, so a catalog removed with git rm is still found.
# No catalog in HEAD at all (not a git folder, wrong path) is an error, never "nothing lost".
set -u
chilpa=${1:?usage: lost-texts.sh CHILPA_DIR}
files=$(git -C "$chilpa" ls-tree -r --name-only HEAD -- crates/chilpa-i18n/translations)
if [ -z "$files" ]; then
    echo "lost-texts: no catalog of Chilpa found in HEAD of $chilpa; nothing was checked" >&2
    exit 1
fi
lost=$(for f in $files; do
    comm -23 <(git -C "$chilpa" show "HEAD:$f" | grep -E "^msgid " | sort -u) <( { grep -E "^msgid " "$chilpa/$f" 2>/dev/null || true; } | sort -u)
done)
[ -z "$lost" ] && exit 0
echo "$lost"
exit 1
