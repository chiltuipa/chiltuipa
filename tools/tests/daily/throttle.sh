#!/bin/bash
# Passes what comes in on stdin to stdout at about 530 KB/s at most (up to 16 KB every 30 ms). Used behind ncat as the
# slow link to the music server, so that a long song is not all downloaded when the server goes away.
# A read that gives what is there (small answers come at once); the end of the input ends the loop.
err=$(mktemp); trap 'rm -f "$err"' EXIT
while :; do
    dd bs=16384 count=1 2>"$err"
    grep -q '^0+0 records in' "$err" && break
    sleep 0.03
done
