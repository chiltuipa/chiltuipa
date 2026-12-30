#!/bin/bash
# Runs INSIDE the terminal under test. `script` is the pty proxy: it sits between the terminal and the program and
# writes everything the program sent to stream.log (probe.log for the --probe run); the program sees a real tty.
cd "$CHECK_OUT" || exit 1
# the window may still be getting its size (a tiling compositor makes it fullscreen after it opens): wait until it stands
last=; same=0
for _ in $(seq 40); do now=$(stty size); [ "$now" = "$last" ] && same=$((same + 1)) || same=0; last=$now; [ $same -ge 4 ] && break; sleep 0.25; done
echo "$last" > size.txt
stty -g > stty-before.txt
script -q -f -E never --log-out probe.log -c "${PROBE_COMMAND:-$CHILTUIPA_BIN --probe}"
date +%s.%N > start-time.txt
script -q -f -E never --log-out stream.log -c "$MAIN_COMMAND"
echo "$?" > exit-code.txt
stty -g > stty-after.txt
# Whatever the terminal still types into the shell now is garbage (late answers to the program's questions).
IFS= read -r -t 3 -n 300 junk
printf "%s" "$junk" | od -c | head -3 > junk.txt
printf "%s" "$junk" | wc -c > junk-bytes.txt
echo done > done.flag
sleep 3600
