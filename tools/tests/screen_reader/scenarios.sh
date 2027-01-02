#!/bin/bash
# The scenarios. Runs INSIDE the container after session.sh is ready.
# A check marked BUG=<issue> is a known bug: it is expected to fail, and it
# turns into an error when it starts to pass, so the marker gets removed.
# shellcheck disable=SC1091
. /bench/lib.sh
: > "$RESULTS/report.md"
# Closes what is open and goes to the first row of a tab. The tabs are Home, Albums, Artists, Tracks.
albums() { press Escape; press Escape; press Escape; command_line "go library"; press Home; }
command_line() { press colon; typeit "$1"; press Return; }

section "Start (home page)"
# At start, what Orca said is in the log before our mark. Nothing is pressed: the first row has to be
# said by itself when the library is read.
wait_said 'Morning Field|Stones' 120 || { _result "Orca spoke at start" 1 "" "Orca did not speak at start"; }
SAID=$(cat "$LOG"); SAID_FLAT=$(tr '\n' ' ' <<<"$SAID" | tr -s ' ')
record "the start, without a key"
spoken "the page title / program name is spoken at start" 'Chiltuipa'
spoken "the first album is spoken at start" 'Morning Field|Stones'
if grep -qE 'Morning Field|Stones' <<<"$SAID_FLAT"; then no_garbage "no drawing characters in what is spoken at start"; else _result "no drawing characters in what is spoken at start" 1 "" "no sentence of ours was spoken at start"; fi
spoken "the active tab is named as selected or current" 'Home[ ,.]*(selected|current|active)'
press End; press Home   # let Orca settle on the window before the first checked key
press j; record "j on the home page"
spoken "j speaks a row of the home page" 'Morning Field|Stones|Start of list|End of list'
press Down; record "Down on the home page"
press End; press Down; record "Down at the last row of the home page"
spoken "Down at the last row of the home page speaks the end of the list" 'End of list'

section "Home: Discover after a play, and the view key (a screen reader always gets the list, never shelves)"
# Discover needs at least one play (it learns the taste from what was played): a song is played first, then the list is
# asked for again. Its rows are read as "Discover. Title, Artist. Reason." The reason is a sentence.
press Home; press Return; press Return; record "a song is played from the home page, for the taste of Discover"
spoken "the play that gives Discover its taste is spoken" 'playing: '
press Escape; press Escape; record "Esc back to the home page"
command_line "discover again"; record ":discover again"
# The new list is made in the background: the rows (with their reasons) are on the screen when it is there.
for _ in $(seq 40); do sleep 1; screen_text | grep -qE 'Not played yet|Like |More by|Same genre|Same decade' && break; done
settle 3 20
press Home; press j; record "j on the first row of the home page (Discover)"
spoken "a Discover row names its section, then the record and its reason" 'Discover[.,:]? .*(Not played yet|Like |More by|Same genre|Same decade)'
press v; record "v on the home page"
spoken "v says which view the page is in, as a sentence" 'Home: lines'
press Home; press Down; record "Down after v"
spoken "the list is still one row for each line after v" 'Discover|Morning Field|Stones|End of list'
press Escape; command_line "queue clear"; record ":queue clear"   # nothing of this play stays for the sections after

section "Library (Albums tab)"
press Home; press g t; record "gt (next tab)"
spoken "the new tab is named" 'Tab Albums, 2 of 4'
spoken "the first row of the new tab is spoken" 'Morning Field'
press End; press Home; record "Home on the album list"
spoken "Home speaks the first album" 'Morning Field'
press Down; record "Down on the album list"
spoken "Down on the album list speaks the next album" 'Stones'
spoken "Down speaks the selected album" 'Stones'
cursor_on "the cursor is on the selected album (Down)" 'Stones'
press Up; record "Up on the album list"
spoken "Up speaks the selected album" 'Morning Field'
cursor_on "the cursor is on the selected album (Up)" 'Morning Field'
for round in 1 2 3; do
  press j; record "j (vi key) on the album list, round $round"
  spoken "j speaks the selected album (vi keymap), round $round" 'Stones'
  not_spoken "j speaks only that album, round $round" 'Morning Field'
  cursor_on "the cursor is on the selected album (j), round $round" 'Stones'
  press k; record "k (vi key) on the album list, round $round"
  spoken "k speaks the selected album (vi keymap), round $round" 'Morning Field'
  cursor_on "the cursor is on the selected album (k), round $round" 'Morning Field'
done
press Down; press Down; record "Down at the end of the list"
spoken "Down at the end of the list speaks the end of the list" 'End of list'
said_once "Down at the end of the list says it once" 'End of list'
press Down; spoken "a second Down at the end says it again" 'End of list'
press j; record "j at the end of the list"
spoken "j at the end of the list says that it is the end" 'End of list'
said_once "and j says it once" 'End of list'
press k; spoken "k after the end speaks the album" 'Morning Field'
press k; spoken "k at the start says that it is the start" 'Start of list'

section "Album page"
albums; press Return; record "Enter on an album"
spoken "the album title is spoken when its page opens" 'Morning Field'
spoken "the first track is spoken" 'Dew'
no_garbage "no drawing characters on the album page"
cursor_on "the cursor is on the first track" 'Dew'
press Down; record "Down on the track list"
spoken "Down speaks the selected track" 'Gate'
cursor_on "the cursor is on the selected track" 'Gate'
press j; record "j on the track list"
spoken "j speaks the selected track" 'Lark'
cursor_on "the cursor is on the selected track (j)" 'Lark'
press Escape

section "Search"
press slash; record "/"
spoken "the search prompt is spoken" 'search'
typeit sto; record "typing a search"
not_spoken "typing does not read the page again" 'Nothing playing'
press Return; record "Enter in a search"
spoken "search results are spoken" 'Stones'
spoken "a result group is named" 'Albums|Tracks'
cursor_on "the cursor is on a result" 'Rain|Stones|Moss|Lantern'
albums

section "Queue"
press Return; press a; record "a (add to the queue)"
said_once "adding to the queue is confirmed in words exactly once" 'Added to the queue'
press j; press a; record "a on the next track"
said_once "the second one is confirmed too exactly once" "Added to the queue"
press space; spoken "pause is said in words on the album page" "paused"
press q; record "q (queue page)"
said_once "the queue page title is spoken exactly once" 'Queue'
spoken "the queued track is spoken" 'Dew'
spoken "the next track is spoken" 'Gate'
cursor_on "the cursor is on the queued track" 'Dew|Gate'
no_garbage "no drawing characters on the queue page"
press Home; press End; press k; record "k on the queue page"
spoken "k speaks the row of the queue" 'Dew|Start of list'
press Down; record "Down on the queue page"
spoken "Down speaks the row of the queue" 'Gate'
press d; record "d (remove from the queue)"
spoken "an edit of the queue is said in words" 'Remove from queue'
press u; record "u (undo)"
spoken "undo is said in words" 'Undo queue edit'
press Escape; record "leaving the queue page"
spoken "leaving the queue page speaks the row one is on" 'Morning Field'
albums

section "Help"
press question; record "? (help)"
said_once "the help page title is spoken exactly once" 'Keyboard Shortcuts'
spoken "a key and its command are spoken together" 'Space.*Play|:play'
no_garbage "no drawing characters or arrows-as-boxes on the help page"
for key in j Down Down k Up; do
  press "$key"; record "$key on the help page"
  speaks_sheet_line "$key on the help page speaks the first line of the sheet" "Keyboard Shortcuts"
done
press Escape; record "leaving the help"
spoken "leaving the help speaks the row one is on" 'Morning Field'
albums

section "Command line"
press colon; record ": (command line)"
something_spoken "opening the command line says something"
spoken "the command line prompt shows what to type" 'Command line'
typeit "bogus"; press Return; record "an unknown command"
said_once "an unknown command is spoken as an error exactly once" 'Unknown command'
spoken "the error is a whole sentence ending with a full stop" 'Unknown command; enter :help\.'
press Escape
command_line "add /nonexistent"; record "adding a folder that is not there"
said_once "a missing folder is spoken as an error exactly once" '/nonexistent does not exist'
not_spoken "the error is plain language, not an operating system code" 'os error'
press Escape
command_line "set playback.gapless maybe"; record "a refused setting"
said_once "a refused setting is spoken as an error exactly once" 'Invalid preference value'
press Escape

section "Settings page"
command_line "go settings"; record ":go settings"
said_once "the settings page title is spoken exactly once" 'Settings'
no_garbage "no drawing characters on the settings page"
rows_speak "settings" 6
press Home; press Return; record "Enter on a setting"
something_spoken "Enter on a setting says something"
press Escape; press Escape; press Escape
command_line "go settings"
press slash; typeit "zzzz"; record "a search without a result"
spoken "a search without a result is said" 'No setting matches'
press Escape; press Escape; press Escape; record "leaving the settings page"
albums; cursor_on "after the settings page the cursor is on an album" 'Morning Field'

section "Plugins page"
command_line "plugins"
# "Plugins: Loading…" comes first when the list takes longer than the speech: Chilpa asks for its catalogs before it.
something_spoken ":plugins says something while the plugins are being read"
wait_said 'Plugins [0-9]+ installed' 45; collect; record ":plugins"
# The heading with its count, because a sentence about plugins (as root: that they do not run) holds the word as well.
said_once "the plugins page title is spoken exactly once" 'Plugins [0-9]+ installed'
not_spoken "nothing is said of an empty page before the plugins are read" '(^|[^0-9])0 installed|No plugin is installed'
no_garbage "no drawing characters on the plugins page"
rows_speak "plugins" 4
press Home; press Return; record "Enter on a plugin"
if [ "$(id -u)" = 0 ]; then   # Chilpa starts no plugin as root; run.sh takes a plain user with BENCH_SOURCES=1
  spoken "why the plugin does not run is said in words" "do not run while Chilpa runs as root"
else
  spoken "what the plugin asks to be allowed is spoken" "asks to be allowed"
  press n; record "n (no)"
  spoken "a refusal is said in words" "The plugin stays off"
fi
press u; record "u (remove a plugin)"
spoken "the question before a plugin is removed is spoken" 'Remove .?Bench first'
press n; record "n (no)"
spoken "that the plugin stays is said in words" "The plugin stays"
press Escape; record "leaving the plugins page"
spoken "leaving the plugins page speaks the row one is on" 'Morning Field'
press Escape; albums

section "Music servers page"
command_line "servers"; record ":servers"
said_once "the servers page title is spoken exactly once" 'Music servers'
said_once "a page without servers says how to add one, exactly once" 'No servers yet\. Press a to add one'
cursor_on "the cursor is on that sentence" 'No servers yet'
press a; record "a (add a server)"
spoken "the kinds of server are spoken" '1 Navidrome'
press 1; record "1 (Navidrome)"
spoken "the field that waits for text is named" 'Address of the server'
typeit "http://127.0.0.1:9"; press Return; settle 3; collect; record "Enter on an address nothing answers at"
spoken "the error is spoken and the field is named again" 'the connection failed.*Address of the server'
no_garbage "no drawing characters on the servers page"
press Escape; record "leaving the setup"
spoken "leaving the setup says where one is" 'No servers yet'
press Escape; record "leaving the servers page"
spoken "leaving the servers page speaks the row one is on" 'Morning Field'
albums

section "Information page"
press Return; command_line "info"; record ":info"
said_once "the information page title is spoken exactly once" 'Track and album information'
spoken "the page speaks what it knows of the track" 'Anna Bell'
no_garbage "no drawing characters on the information page"
press Escape; record "leaving the information page"
cursor_on "after the information page the cursor is on the track" 'Dew'
albums

section "Files opened from outside"
command_line "open /nonexistent"; record ":open of a file that is not there"
said_once "a missing file is spoken as an error exactly once" 'That file or folder is not there'
press Escape
command_line "open /music/Anna Bell/Morning Field"; settle 2; collect; record ":open of a folder"
spoken "what was opened is said in words" 'Opened Morning Field, 3 tracks'
rows_speak "opened files" 2
press P; record "P on an opened file"
spoken "why it goes into no playlist is said" 'Only tracks in the library can be added to a playlist'
press Escape; albums

section "Library folders"
press shift+t; record "T (library folders)"
spoken "the folders page and its first folder are spoken" 'music.*tracks'
no_garbage "no drawing characters on the folders page"
press Return; record "Enter on a folder"
spoken "the first line of the folder is spoken" 'Anna Bell'
press j; record "j on the folders page"
spoken "j speaks the next line" 'Stone Garden|tracks'
press Left; record "Left (one folder up)"
spoken "going up says where one is" 'music.*tracks'
press d; record "d (take the folder out)"
spoken "the question is spoken with its keys" 'Take this folder out of the library\? y yes, n no'
press n; record "n (keep it)"
spoken "keeping it is said" 'Kept'
press r; settle 3; collect; record "r (read again)"
spoken "reading the library again is said" 'Reading the folders of the library again|The library was read again'
press Escape; record "leaving the folders page"
spoken "leaving the folders page speaks the row one is on" 'Morning Field'
albums

section "Silent tracks"
command_line "skipsilent on"; record ":skipsilent on"
spoken "leaving silent tracks out is said in words" 'silent tracks are left out'
command_line "skipsilent off"; record ":skipsilent off"
spoken "playing them is said in words" 'Silent tracks are played'

section "Playlists"
command_line "playlists"; record ":playlists"
said_once "the playlists page title is spoken exactly once" 'Playlists'
said_once "a page without playlists says how to make one, exactly once" 'No playlists yet'
cursor_on "the cursor is on that sentence" 'No playlists yet'
command_line "playlist new Autumn"; record ":playlist new Autumn"
spoken "a new playlist is said in words" 'Made the playlist Autumn'
command_line "playlist new Summer"; command_line "playlist new Winter"
rows_speak "playlists" 4
no_garbage "no drawing characters on the playlists page"
press Home; press D; record "D (delete a playlist)"
said_once "the question before a playlist is deleted is a sentence exactly once" 'Delete the playlist Autumn\? y deletes, n keeps it'
press n; record "n (keep it)"
spoken "that the playlist is kept is said in words" 'Kept Autumn'
press D; press y; record "D and y"
said_once "that a playlist is deleted is said in words exactly once" 'Deleted the playlist Autumn'
albums; press D; record "D on an album"
spoken "D where no playlist is says what to do" 'Open a playlist, or put the cursor on one'
albums; press Return; press P; record "P on a track"
spoken "the title of the picker is spoken" 'Add 1 track to a playlist'
press Down; record "Down in the picker"
spoken "Down speaks the row of the picker" 'Winter'
cursor_on "the cursor is on the row of the picker" 'Winter'
press Up; record "Up in the picker"
spoken "Up speaks the row of the picker" 'Summer'
typeit "wi"; record "typing in the picker"
spoken "typing speaks the row that is left" 'Winter'
no_garbage "no drawing characters in the picker"
press Return; record "Enter in the picker"
spoken "that the track was added is said in words" 'Added 1 track to Winter'
command_line "playlists"; press End; press Return; record "Enter on a playlist"
spoken "the songs of a playlist are spoken" 'Dew'
albums

section "Themes and the first page"
command_line "theme dark"; record ":theme dark"
spoken "a new theme is said in words" 'dark'
command_line "theme pink"; record ":theme pink"
spoken "a theme that is not there is an error in words" 'theme'
press Escape
command_line "start albums"; record ":start albums"
spoken "the choice of the first page is said in words" 'albums page next time'
command_line "start home"; spoken "and back" 'home page next time'

section "Mouse notices"
command_line "mouse off"; record ":mouse off"
spoken "turning the mouse off is said in words" 'mouse'
command_line "mouse on"; record ":mouse on"
spoken "turning the mouse on is said in words" 'mouse'

section "Ratings"
albums; press Return; record "Enter on an album"
press asterisk; record "* (the question)"
spoken "the question for the stars is spoken" '0 to 5 stars'
press 3; record "* 3 (rate the selected track)"
spoken "the new rating is spoken in words" '3 stars: Dew'
something_spoken "rating a track says something"
press j; press k; record "back on the rated track"
spoken "the stars are spoken with the track" '3 stars'
press asterisk; press 3; record "* 3 again (clear the rating)"
spoken "clearing the rating is spoken in words" 'Unrated: Dew'
press f; record "f (favorite)"
spoken "a favorite is spoken in words" 'Favorite: Dew'
press f; record "f again (not a favorite)"
spoken "taking the favorite off is spoken in words" 'Not a favorite: Dew'
albums

section "Playing"
press Return; press Return; record "Enter on a track (play)"
spoken "starting playback is spoken as words" 'playing: Dew'
no_garbage "no progress bar drawing is spoken while playing"
settle 1; mark; sleep 8; collect
silent "playing is quiet when nothing is pressed (no chatter from the clock)"
press z; record "z (cover view)"
said_once "the cover view says so exactly once" 'Cover view'
not_spoken "the arrow between source and output is not read as a sign" 'arrow|right|→'
no_garbage "no drawing characters in the cover view"
press z; record "z again (leave the cover view)"
spoken "leaving the cover view says the row one is on" 'Dew'
press End; press j; record "j at the end of a list while music plays"
spoken "the end of a list is said while music plays" 'End of list'
press Down; spoken "and with Down" 'End of list'
press Home
press space; record "Space (pause)"
spoken "pause is said in words" "paused"
press space; record "Space (play again)"
spoken "playing again is said in words" "playing"
command_line "vol 50"; record ":vol 50"
spoken "the new volume is said in words" 'Volume 50 %'
command_line "sleep 30"; record ":sleep 30"
spoken "the sleep timer is said in words" 'sleep 30 min left'
settle 1; mark; sleep 5; collect
silent "a running sleep timer is quiet"
command_line "sleep off"; record ":sleep off"
spoken "taking the timer back is said" 'Sleep timer off'
# The song starts again: it is 30 seconds long, and a loop cannot start in its last two, where the checks above may have brought it.
press Home; press Return
command_line "loop a"; record ":loop a"
spoken "the start of a loop is said" 'loop from'
command_line "loop off"; record ":loop off"
spoken "letting the loop go is said" 'Loop off'
command_line "lyrics"; record ":lyrics"
spoken "our sentence for the lyrics page is spoken" 'No lyrics,? Notice,? This program does not ask Chilpa.s lyrics service'
# With and without the comma: the page has a gap there, and the sentence that stood under the player as well had a comma.
said_once "our sentence for the lyrics page is spoken exactly once" 'Lyrics,? No lyrics'
no_garbage "no drawing characters on the lyrics page"
press j; record "j on the lyrics page"
something_spoken "j on the lyrics page says something"
command_line "lyrics nonsense"; record ":lyrics nonsense"
spoken "a wrong lyrics command is an error in words" 'Use :lyrics'
press Escape; press Escape; record "leaving the lyrics page"
press space

section "A list longer than the window"
command_line "add /many"; press Escape; albums
for _ in $(seq 60); do press End; caret_line_text | grep -q 'Record 40\|Stones' && screen_text | grep -q 'Record' && break; sleep 1; done
press Home; spoken "Home speaks the first row of the long list" 'Morning Field'
long=0 lost=0
for n in $(seq 1 32); do
  if [ $((n % 2)) = 1 ]; then press Down; else press j; fi
  record "step $n in the long list"
  row=$(caret_line_text | grep -oE 'Record [0-9]+|Stones')
  if [ -n "$row" ] && grep -qF -- "$row" <<<"$SAID_FLAT"; then long=$((long + 1)); else lost=$((lost + 1)); note "lost at step $n: row '$row'"; fi
done
[ "$lost" = 0 ]; _result "every step through a list longer than the window speaks its row" $? "" "$lost of 32 steps did not"
press Next; record "Page Down in the long list"
spoken "Page Down speaks the row it went to" 'Record [0-9]+|Stones'
press Prior; record "Page Up in the long list"
spoken "Page Up speaks the row it went to" 'Record [0-9]+|Stones|Morning Field'
press End; record "End in the long list"
spoken "End in the long list speaks its last rows" 'Record 40'

section "The fold of silent tracks"
albums
for _ in $(seq 8); do caret_line_text | grep -q 'Record 00' && break; press Down; done
press Return; press Home; record "Enter on a record with silent tracks"
press Down; record "Down to the fold"
cursor_on "the cursor is on the fold" 'silent tracks'
spoken "the fold says how many silent tracks it holds" '4 silent tracks'
press Return; record "Enter on the fold"
cursor_on "Enter opens the fold, the cursor on its first track" 'silence'
spoken "the first silent track is spoken" 'silence'
albums

section "Song Swarm"
# Songs in four styles, eight songs each; a list from a jazz song holds the other jazz songs.
press Escape; albums
command_line "swarm 500"; record ":swarm 500"
spoken "a length that is too much is an error in words" 'A Song Swarm has 1 to 100 songs'
press Escape
command_line "swarm again"; record ":swarm again without a list"
spoken "another list where none is open is an error in words" 'Open a Song Swarm first'
press Escape
command_line "add /styles"; press Escape
for _ in $(seq 20); do command_line "search Jazz song 1"; settle 1 5; caret_line_text | grep -q 'Jazz song 1' && break; press Escape; sleep 1; done
press R; wait_said 'songs that fit' 60; collect; record "R on a song"
said_once "the name of the page and what it holds are one sentence (eight songs, fewer than the 25 asked for: it says so)" '[0-9]+ songs fit; the library has no more fitting music'
spoken "and the row it stands on, the song it started from" 'Jazz song 1, [A-Z][a-z]+ .*The song you started from'
for key in j Down; do
  press "$key"; record "$key on a Song Swarm"
  spoken "$key speaks title, artist and reason" 'Jazz song [2-8],? [A-Z][a-z]+ .*Same genre'
  cursor_on "the cursor is on that row ($key)" 'Jazz song [2-8] .*Same genre'
done
for key in k Up; do
  press "$key"; record "$key on a Song Swarm"
  spoken "$key speaks title, artist and reason" 'Jazz song [1-8],? [A-Z][a-z]+ .*(Same genre|The song you started from)'
done
no_garbage "no drawing characters on the page"
press X; record "X (another list)"
spoken "X says that it is another list" 'Another list from the same song'
press W; record "W (save as a playlist)"
spoken "W speaks the name that is typed already" 'Like Jazz song 1'
press Return; record "Enter on the name"
spoken "that it was saved is said in words" 'Added [0-9]+ tracks? to Like Jazz song 1'
press E; record "E (infinite play)"
spoken "E says that infinite play is on, and what it does" 'Infinite play is on: chiltuipa adds songs like the last one'
press E; record "E again"
spoken "E again says that it is off" 'Infinite play is off'
press Escape; albums

section "Song Swarm: songs that fit"
# From a song, the rows are read once each: title, artist and reason, then the sentence of a short list, the
# sentence of a full one and the switch for similar artists with what it does. Nothing is asked of anybody here:
# the bench has no network, and the switch is put back off at the end.
ARTISTS='(Blue Harbor Trio|Quiet Lantern Quartet|Velvet Moth|Harbor Light Ensemble)'
# The section brings its own music (it may be run apart from "Song Swarm"): the folder of generated jazz records.
command_line "add /styles"; settle 3 30; press Escape; albums
for _ in $(seq 20); do command_line "search Jazz song 1"; settle 1 5; caret_line_text | grep -q 'Jazz song 1' && break; press Escape; sleep 1; done
press R; settle 3 30; collect; record "R on a song: a list shorter than asked for"
said_once "a short list says how many songs fit and that the library has no more" '[0-9]+ songs fit; the library has no more fitting music'
for key in j Down k Up; do
  press "$key"; record "$key on a list of songs that fit"
  said_once "$key speaks the title once" 'Jazz song [1-8]'
  said_once "$key speaks the artist once" "$ARTISTS"
  said_once "$key speaks the reason once" 'Same genre|The song you started from'
done
no_garbage "no drawing characters on the list of songs that fit"
press Escape
command_line "swarm 5"; settle 3 30; collect; record ":swarm 5 (a list as long as asked for)"
said_once "a list as long as asked for gives the plain sentence, without the remark about a short list" '5 songs that fit Jazz song 1'
not_spoken "and says nothing of a library without more" 'no more fitting music'
press Escape
command_line "swarm similar on"; record ":swarm similar on"
said_once "the switch says what it does, once" "Similar artists are (asked for: the names of the song.s artist and of up to five like it go to your music server and MusicBrainz|switched on, but Chilpa.s settings let nobody be asked)"
command_line "swarm similar off"; record ":swarm similar off"
said_once "and that it is off again, once" 'Similar artists are not asked for; what Chilpa keeps from its artist pages is used'

press Escape; albums

section "Play words"
# A playlist named by its words plays without end (#241): the line that says so is spoken exactly once.
# "Winter" is the playlist made in the section Playlists.
press Escape; albums
command_line "play winter"; record ":play winter"
said_once "the line of a playlist played by its words is spoken exactly once" 'Playlist.{0,3}Winter.{0,3}: 1 song'
no_garbage "no drawing characters in that line"
# The same for words that start a Song Swarm: the line says from what, once.
press Escape; albums
command_line "swarm Jazz song 1"; record ":swarm Jazz song 1"
said_once "the line of a Song Swarm from words is spoken exactly once" 'Song Swarm from the song.{0,3}Jazz song 1'
no_garbage "no drawing characters in the swarm line"
press Escape; albums

section "Outputs page"
# Last, because it leaves the output of the bench. The first row, the system's output, is there on every host and leads to a
# sound card that does not exist (session.sh), so playing on it is the error a person gets when a device is gone. The rows
# after it depend on the host: without a sound card the next one writes to a file, and that works.
press Escape; albums
command_line "outputs"; record ":outputs"
said_once "the outputs page title is spoken exactly once" 'Outputs'
no_garbage "no drawing characters on the outputs page"
rows_speak "outputs" 2
press Home; press Return; record "Enter on an output"
spoken "choosing an output is said in words" 'Switching output to|Now using|no output|cannot|could not'
press Escape; record "leaving the outputs page"
spoken "leaving the outputs page speaks the row one is on" 'Morning Field'
albums; press Return; press Return
# The other ways to the system's sound are tried first, so the error can take some seconds.
for _ in $(seq 30); do grep -qi 'the device is gone' <<<"$SAID_FLAT" && break; sleep 1; collect; done
settle 3 20; collect; record "playing on a device that is not there"
spoken "an output that fails is an error in words" 'the device is gone'
not_spoken "and not a code" 'os error|ENOENT|errno'

section "The log of what was spoken"
# The module is still running and was never asked to quit, and the log exists and has text: a module that died
# along the way, or never started, leaves a log that proves nothing.
pid=$(cat /run/bench/module.pid 2>/dev/null)
if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && [ ! -e /run/bench/module.quit ] && [ -s "$LOG" ]; then broke=0; else broke=1; fi
_result "the module that writes the log ran to the end (claims no speech; red means this run proves nothing)" "$broke" "" "module pid '${pid:-none}' alive: $([ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && echo yes || echo no); quit marker: $([ -e /run/bench/module.quit ] && echo yes || echo no); log: $(wc -c < "$LOG" 2>/dev/null || echo missing) bytes"

finish
