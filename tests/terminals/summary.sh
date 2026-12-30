#!/bin/bash
# summary.sh OUT TERMINAL VIA VERSION PROBE: a markdown table of the steps of one terminal
out=$1 green=$(grep -c $'\tgreen\t' "$1/results.tsv") red=$(grep -c $'\tred\t' "$1/results.tsv")
echo "### $2${3:+ ($3)}: $green green, $red red"
echo
echo "Version: \`$4\`. Protocol: \`$5\`."
echo
echo "| Step | Result | Detail |"
echo "| --- | --- | --- |"
while IFS=$'\t' read -r step verdict detail; do echo "| $step | $verdict | ${detail//|/\\|} |"; done < "$1/results.tsv"
