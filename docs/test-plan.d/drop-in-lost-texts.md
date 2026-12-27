order: 120
risk: The drop-in check that Chilpa's own texts are not lost passes when a text is really removed, or fails when one only moved
test: `.github/scripts/tests/lost-texts-test.sh`: a text of ours added, inserted before a neighbour, a reordered catalog (all pass), a Chilpa text removed and a catalog gone (both fail and print the text); seen red with a check that always passes
where: `drop-in.yml`, job `crates` (the first job of the drop-in)
state: exists
