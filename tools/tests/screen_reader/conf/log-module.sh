#!/bin/bash
# The speech output of the bench: a module of Speech Dispatcher (its protocol over stdin and stdout) that writes
# every text it is given to speak to a file and says at once that it was spoken. The module for shell commands that
# comes with Speech Dispatcher (sd_generic) crashed under load, so the rest of a run was silent, and it handed the
# text to a shell, where a quotation mark in a sentence broke it.
export LC_ALL=C.UTF-8
log=/run/bench/speech.log
say() { printf '%s\n' "$@"; }
# The lines up to the one with a single dot; a line that starts with a dot comes with a second one before it.
body() { local line; text=; while IFS= read -r line; do [ "$line" = . ] && break; text+=${line#.}$'\n'; done; text=${text%$'\n'}; }
# The text comes as SSML: the tags go, the five entities become their characters, the ampersand last.
plain() {
    text=$(sed -E ':a;N;$!ba;s/<[^<>]*>//g' <<<"$text"$'\n')
    text=${text//&lt;/<}; text=${text//&gt;/>}; text=${text//&quot;/\"}; text=${text//&apos;/\'}; text=${text//&amp;/\&}
}
while IFS= read -r order; do
    case $order in
        INIT) echo $$ > /run/bench/module.pid; say "299-speech goes to $log" "299 OK LOADED SUCCESSFULLY" ;;
        AUDIO) say "207 OK RECEIVING AUDIO SETTINGS"; body; say "203 OK AUDIO INITIALIZED" ;;
        LOGLEVEL) say "207 OK RECEIVING LOGLEVEL SETTINGS"; body; say "203 OK LOG LEVEL SET" ;;
        SET) say "203 OK RECEIVING SETTINGS"; body; say "203 OK SETTINGS RECEIVED" ;;
        "LIST VOICES"*) say $'200-m\ten\tnone' "200 OK VOICE LIST SENT" ;;
        SPEAK | CHAR | KEY | SOUND_ICON)
            say "202 OK RECEIVING MESSAGE"; body; plain
            printf '%s\n' "$text" >> "$log"
            say "200 OK SPEAKING" "701 BEGIN" "702 END" ;;
        STOP | PAUSE) ;;
        DEBUG*) say "200 OK DEBUGGING SET" ;;
        QUIT) : > /run/bench/module.quit; say "210 OK QUIT"; exit 0 ;;
        *) say "300 ERR UNKNOWN COMMAND" ;;
    esac
done
