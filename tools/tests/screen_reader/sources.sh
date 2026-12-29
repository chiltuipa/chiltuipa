#!/bin/bash
# Scenario "Sources in a search" (#244). Runs INSIDE the container, after scenarios.sh, with BENCH_SOURCES=1 only:
# a source plugin runs in Chilpa's sandbox (bubblewrap), which needs a container that may make namespaces.
# Two sources answer a search; every row names its source once, and nothing of a sign is spoken.
# shellcheck disable=SC1091,SC2154
. /bench/lib.sh

section "Sources in a search"
press Escape; press Escape; press Escape; command_line() { press colon; typeit "$1"; press Return; }
# Both plugins are allowed on their page, as a listener does it.
command_line "plugins"
for id in quartz sunwave; do
  press Home
  for _ in $(seq 12); do caret_line_text | grep -qi "Bench $id" && break; press Down; done
  press Return
  if [ "$id" = quartz ]; then
    spoken "what the plugin asks to be allowed is spoken" "asks to be allowed"
    press n; spoken "a refusal is said in words" "The plugin stays off"
    press Return
  fi
  # y counts only after all that the plugin asks for was read: Down to the question itself.
  for _ in $(seq 12); do grep -qi "turn it on?" <<<"$SAID_FLAT" && ! grep -qi "It asks to be allowed" <<<"$SAID_FLAT" && break; press Down; done
  press y; settle 2 10
done
press Escape
for show in icon word off; do
  command_line "source $show"
  press slash; typeit "morning"; press Return; settle 3 20
  press Home
  library='' quartz='' sunwave=''
  for _ in $(seq 24); do
    press Down
    no_signs "no sign is spoken on a row (:source $show)"
    if grep -qi 'Morning Quartz' <<<"$SAID_FLAT"; then said_once "a row of the first source says its name once (:source $show)" 'Bench quartz'; quartz=1
    elif grep -qi 'Morning Sunwave' <<<"$SAID_FLAT"; then said_once "a row of the second source says its name once (:source $show)" 'Bench sunwave'; sunwave=1
    elif grep -qi 'Anna Bell.*library' <<<"$SAID_FLAT"; then said_once "a row of the library says so once (:source $show)" '\blibrary\b'; library=1
    fi
    grep -qi 'End of list' <<<"$SAID_FLAT" && break
  done
  [ -n "$library" ] && [ -n "$quartz" ] && [ -n "$sunwave" ]
  _result "rows of the library and of both sources were met (:source $show)" $? "" "library '$library' quartz '$quartz' sunwave '$sunwave'"
  press Escape
done
finish
