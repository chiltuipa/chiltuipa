# Roadmap

What chiltuipa will be able to do, in the order it is planned. The order can
change with what people ask for. Bugs, wishes and ideas are welcome as
[issues](https://github.com/chiltuipa/chiltuipa/issues).

A ticked line is in a build you can install. A feature comes out as soon as
it is tested and reviewed.

The list is kept up with the code: every pull request that finishes a feature ticks
its line in the same change, and a new wish gets a line when it is accepted. A ticked line says
since which version, as "(since 0.1.0-2)"; a script checks this (see [releasing](releasing.md)).
Finished lines move to the section "Done" at the end of this page, by hand, with their "since" text.

One piece of work runs through the page: the player protocol (`chilpa-chiltuipa-remote`), one protocol that
first lets a window talk to a player in the background, then the shell and status bars, then
Chilpa, then another machine. Its steps are [#38](https://github.com/chiltuipa/chiltuipa/issues/38), [#232](https://github.com/chiltuipa/chiltuipa/issues/232), [#9](https://github.com/chiltuipa/chiltuipa/issues/9), and [#357](https://github.com/chiltuipa/chiltuipa/issues/357) with [#41](https://github.com/chiltuipa/chiltuipa/issues/41).

The releases below stand in the order they are planned; each has a [milestone](https://github.com/chiltuipa/chiltuipa/milestones). There are no dates: every open line says how much work it is (small, medium or large), and a release goes out when its checks and reviews are done. What Chilpa already has or is building we use through its own calls; ours is only the layer on top.

## Now: 0.5.2, works with Chilpa 0.1.7

- [x] Chilpa 0.1.7: chiltuipa opens its library (version 76), asks before it raises an older library and keeps a copy (part of [#286](https://github.com/chiltuipa/chiltuipa/issues/286)) (since 0.5.2) · small

## 0.5.1, covers, slow servers and small repairs

A ticked line with "part of" is what 0.5.1 has of a larger issue; the issue itself stays open on a line of its own.

- [x] Covers in the right place in foot and xterm inside tmux ([#310](https://github.com/chiltuipa/chiltuipa/issues/310)) (since 0.5.1) · small
- [x] Replaced or deleted files: say what to do ([#248](https://github.com/chiltuipa/chiltuipa/issues/248)) (since 0.5.1) · medium
- [x] One key that plays the chosen playlist or album, the same paging keys in every list ([#291](https://github.com/chiltuipa/chiltuipa/issues/291)) (since 0.5.1) · small
- [x] Plugins: smaller points of the page ([#361](https://github.com/chiltuipa/chiltuipa/issues/361)) (since 0.5.1) · medium
- [x] Radio: smaller points from its review ([#362](https://github.com/chiltuipa/chiltuipa/issues/362)) (since 0.5.1) · small
- [x] Boss key (`:boss`): classic 1980s spreadsheet screen ([#428](https://github.com/chiltuipa/chiltuipa/issues/428)) (since 0.5.1) · small
- [x] Song Swarm: seed from the highlighted playlist, album, artist, or song ([#434](https://github.com/chiltuipa/chiltuipa/issues/434)) (since 0.5.1) · small
- [x] Song Swarm from a playing song that the library does not have, or has under another copy ([#451](https://github.com/chiltuipa/chiltuipa/issues/451)) (since 0.5.1) · small
- [x] Song Swarm: no songs that come in only through a namesake or the decade; better a short list that fits than a long one ([#476](https://github.com/chiltuipa/chiltuipa/issues/476)) (since 0.5.1) · medium
- [x] The first song after `:detach` waits up to four seconds for the services to be ready (part of [#299](https://github.com/chiltuipa/chiltuipa/issues/299)) (since 0.5.1)
- [x] An album in several editions plays each one by disc and track number (part of [#5](https://github.com/chiltuipa/chiltuipa/issues/5)) (since 0.5.1)
- [x] Playlists: move songs and take them out, undo, rename (part of [#12](https://github.com/chiltuipa/chiltuipa/issues/12)) (since 0.5.1)
- [x] Save the queue as a playlist with `W` (part of [#16](https://github.com/chiltuipa/chiltuipa/issues/16)) (since 0.5.1)
- [x] Chilpa's themes by name, your own theme files, and the themes `bunny`, `ribbon` and `turbo` (part of [#25](https://github.com/chiltuipa/chiltuipa/issues/25), [#406](https://github.com/chiltuipa/chiltuipa/issues/406)) (since 0.5.1)
- [x] A stream that stops because its output is gone keeps saying so (part of [#35](https://github.com/chiltuipa/chiltuipa/issues/35)) (since 0.5.1)
- [x] Screen reader: the cursor stands on the message of a page without rows (part of [#210](https://github.com/chiltuipa/chiltuipa/issues/210)) (since 0.5.1)
- [x] Clearer words for a failed save and for wrong options, no invisible characters in pasted commands (part of [#223](https://github.com/chiltuipa/chiltuipa/issues/223)) (since 0.5.1)
- [x] Quitting ends a player in the background that has stopped answering (part of [#231](https://github.com/chiltuipa/chiltuipa/issues/231)) (since 0.5.1)
- [x] A song without an artist takes the name from its album (part of [#285](https://github.com/chiltuipa/chiltuipa/issues/285)) (since 0.5.1)
- [x] A song without a title shows the name of its file (part of [#286](https://github.com/chiltuipa/chiltuipa/issues/286)) (since 0.5.1)
- [x] A server that is away is named, and the check is shown (part of [#294](https://github.com/chiltuipa/chiltuipa/issues/294)) (since 0.5.1)
- [x] Covers from a folder such as `Artwork` (part of [#300](https://github.com/chiltuipa/chiltuipa/issues/300)) (since 0.5.1)
- [x] Home: no stray cursor, no nameless records in Discover (part of [#301](https://github.com/chiltuipa/chiltuipa/issues/301)) (since 0.5.1)
- [x] The menu at the pointer with the right button (part of [#302](https://github.com/chiltuipa/chiltuipa/issues/302)) (since 0.5.1)
- [x] The player bar tells two servers of the same kind apart (part of [#304](https://github.com/chiltuipa/chiltuipa/issues/304)) (since 0.5.1)
- [x] `:intro matrix` (part of [#306](https://github.com/chiltuipa/chiltuipa/issues/306)) (since 0.5.1)
- [x] A start names the network share it waits for and can be ended (part of [#326](https://github.com/chiltuipa/chiltuipa/issues/326)) (since 0.5.1)
- [x] macOS and Windows say that music without a window is not there yet (part of [#328](https://github.com/chiltuipa/chiltuipa/issues/328)) (since 0.5.1)
- [x] Signs for the pages and `:icons on | off` (part of [#333](https://github.com/chiltuipa/chiltuipa/issues/333)) (since 0.5.1)
- [x] Stop after this song: `:stopafter` and `:sleep end` (part of [#352](https://github.com/chiltuipa/chiltuipa/issues/352)) (since 0.5.1)
- [x] The player in the background uses less memory with a large library (part of [#395](https://github.com/chiltuipa/chiltuipa/issues/395)) (since 0.5.1)
- [x] Radio stations play on the speakers of the network (part of [#47](https://github.com/chiltuipa/chiltuipa/issues/47)) (since 0.5.1)
- [x] Settings: every row can be changed there or opens the page where it is, and Esc comes back to it ([#468](https://github.com/chiltuipa/chiltuipa/issues/468)) (since 0.5.1) · medium
- [x] The first screen within about a second, also after plugin updates and while another program writes to the library, and a waiting screen that names what it waits for ([#469](https://github.com/chiltuipa/chiltuipa/issues/469)) (since 0.5.1)

## 0.5.3, casting, speed, reuse and proof

- [ ] After `:detach`, the bar shows the sign of the streaming service and the name of the record ([#299](https://github.com/chiltuipa/chiltuipa/issues/299)) · small
- [ ] Keep editions of an album apart ([#5](https://github.com/chiltuipa/chiltuipa/issues/5)) · medium
- [x] Playlists: several songs at once, playlist files, doubles and gone songs, sort, merge and split (part of [#12](https://github.com/chiltuipa/chiltuipa/issues/12)) (since 0.5.2)
- [x] Playlists: rename, reorder, take out, import and export, also at music servers and plugins where they allow it ([#12](https://github.com/chiltuipa/chiltuipa/issues/12)) (since 0.5.3) · large
- [ ] Save the queue as a playlist, several queues side by side ([#16](https://github.com/chiltuipa/chiltuipa/issues/16)) · medium
- [ ] Colours and themes, including bunny and ribbon ([#25](https://github.com/chiltuipa/chiltuipa/issues/25), [#406](https://github.com/chiltuipa/chiltuipa/issues/406)) · large
- [ ] The music goes on when the sound moves to a Bluetooth headset ([#35](https://github.com/chiltuipa/chiltuipa/issues/35)) · medium
- [ ] Player in the background: what is still missing ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)) · medium
- [ ] Screen reader: everything said once, the cursor on the message ([#210](https://github.com/chiltuipa/chiltuipa/issues/210)) · small
- [x] Screen reader: the end of a list and the sentence of an empty page are written once (part of [#210](https://github.com/chiltuipa/chiltuipa/issues/210)) (since 0.5.3)
- [ ] Notices in the right colour, a clear word on an SQLite that is too old ([#223](https://github.com/chiltuipa/chiltuipa/issues/223)) · medium
- [ ] A seek near the end never stops the player ([#231](https://github.com/chiltuipa/chiltuipa/issues/231)) · medium
- [ ] Songs without an artist: take the name from the album or folder, look up compilations on request ([#285](https://github.com/chiltuipa/chiltuipa/issues/285)) · medium
- [ ] A music server that is slow or away: wait, say so, go on ([#294](https://github.com/chiltuipa/chiltuipa/issues/294)) · large
- [ ] Covers arrive by themselves and are the same everywhere, also from a folder such as `Artwork` ([#300](https://github.com/chiltuipa/chiltuipa/issues/300)) · large
- [ ] Home and artist page: small faults of the first screens ([#301](https://github.com/chiltuipa/chiltuipa/issues/301)) · medium
- [ ] Mouse: menu at the pointer, copying, the queue and the player's buttons ([#302](https://github.com/chiltuipa/chiltuipa/issues/302)) · large
- [x] The notice that a server is away, and the wait for it, tell two servers of the same kind apart ([#304](https://github.com/chiltuipa/chiltuipa/issues/304)) (since 0.5.3) · small
- [ ] Checked in as many real terminals as possible ([#305](https://github.com/chiltuipa/chiltuipa/issues/305)) · medium
- [ ] First start of a new version: `:intro matrix` animation ([#306](https://github.com/chiltuipa/chiltuipa/issues/306)) · medium
- [ ] Song Swarm: never ending, and by how a song sounds ([#312](https://github.com/chiltuipa/chiltuipa/issues/312)) · large
- [ ] Start and end at once when a network share does not answer ([#326](https://github.com/chiltuipa/chiltuipa/issues/326)) · medium
- [ ] Music without a window on macOS and Windows ([#328](https://github.com/chiltuipa/chiltuipa/issues/328)) · large
- [ ] Song Swarm: remembers recent lists with two windows, reads the similar artists a desktop Chilpa has kept ([#330](https://github.com/chiltuipa/chiltuipa/issues/330)) · small
- [ ] Signs for the pages and `:icons on | off` ([#333](https://github.com/chiltuipa/chiltuipa/issues/333)) · medium
- [ ] macOS: an installer package ([#338](https://github.com/chiltuipa/chiltuipa/issues/338)) · small
- [ ] Tests that do not depend on luck ([#344](https://github.com/chiltuipa/chiltuipa/issues/344)) · medium
- [ ] Stop after this song ([#352](https://github.com/chiltuipa/chiltuipa/issues/352)) · small
- [ ] Beta stream: a build of `main` each night, for those who want it early ([#359](https://github.com/chiltuipa/chiltuipa/issues/359)) · medium
- [ ] Radio: every station plays, and in full quality ([#382](https://github.com/chiltuipa/chiltuipa/issues/382)) · large
- [ ] Light on small computers: smaller background player memory on large libraries ([#395](https://github.com/chiltuipa/chiltuipa/issues/395)) · medium
- [ ] Korean translation ([#405](https://github.com/chiltuipa/chiltuipa/issues/405)) · small
- [ ] Send album art when streaming to a device with a display ([#411](https://github.com/chiltuipa/chiltuipa/issues/411)) · small
- [ ] Chiltuipa and Chilpa on one computer, own setup or shared ([#9](https://github.com/chiltuipa/chiltuipa/issues/9)) · large
- [ ] Usable for everybody: the rest of the screen reader mode ([#26](https://github.com/chiltuipa/chiltuipa/issues/26)) · large
- [ ] Fast with large libraries ([#28](https://github.com/chiltuipa/chiltuipa/issues/28)) · large
- [ ] Sonos ([#47](https://github.com/chiltuipa/chiltuipa/issues/47)) · large
- [ ] A tag builds, proves and publishes all packages ([#214](https://github.com/chiltuipa/chiltuipa/issues/214)) · large
- [ ] Proof that can be checked in seconds ([#236](https://github.com/chiltuipa/chiltuipa/issues/236)) · large
- [ ] Tests with real libraries and an existing Chilpa setup ([#286](https://github.com/chiltuipa/chiltuipa/issues/286)) · medium
- [ ] A fuller web page and tested README first steps ([#327](https://github.com/chiltuipa/chiltuipa/issues/327)) · medium
- [ ] Play to a TV or a speaker in the network: `:cast` ([#335](https://github.com/chiltuipa/chiltuipa/issues/335)) · large
- [ ] Speakers: albums and playlists without a gap between songs, on Google Cast, Sonos and DLNA ([#435](https://github.com/chiltuipa/chiltuipa/issues/435)) · medium
- [ ] Reuse upstream Chilpa crates and drop duplicate code ([#437](https://github.com/chiltuipa/chiltuipa/issues/437)) · medium
- [ ] Song Swarm as a DJ: crossfade, bass swap and beat matching, here and on speakers ([#445](https://github.com/chiltuipa/chiltuipa/issues/445)) · large
- [x] The first part of Song Swarm as a DJ: a mixer that blends two songs into one stream ([#459](https://github.com/chiltuipa/chiltuipa/issues/459)) (since 0.5.3) · large
- [x] Outputs page: say in plain words whether the sound arrives unchanged ([#463](https://github.com/chiltuipa/chiltuipa/issues/463)) (since 0.5.3) · small
- [x] Song Swarm and music servers use the database instead of reading the whole library again ([#466](https://github.com/chiltuipa/chiltuipa/issues/466)) (since 0.5.3) · large

## 0.5.4, several computers

- [ ] Hand files and links to a chiltuipa that is already running ([#23](https://github.com/chiltuipa/chiltuipa/issues/23)) · medium
- [ ] Control a player on another machine ([#41](https://github.com/chiltuipa/chiltuipa/issues/41)) · large
- [ ] A computer that is always ready to play, such as a small ARM box at the stereo ([#217](https://github.com/chiltuipa/chiltuipa/issues/217)) · large
- [ ] An icon in the panel while music plays in the background ([#297](https://github.com/chiltuipa/chiltuipa/issues/297)) · small
- [ ] One listener on several computers: plays, ratings, playlists and settings are merged ([#355](https://github.com/chiltuipa/chiltuipa/issues/355)) · large
- [ ] Computers with chiltuipa find each other, pair once and talk safely ([#357](https://github.com/chiltuipa/chiltuipa/issues/357)) · large

## 0.5.5, a large library in hand

- [ ] Settings page complete, and changing a key ([#11](https://github.com/chiltuipa/chiltuipa/issues/11)) · large
- [ ] Genres, years, composers, saved filters, sorting by rating ([#14](https://github.com/chiltuipa/chiltuipa/issues/14)) · large
- [ ] Music servers: edit, DLNA, offline albums ([#19](https://github.com/chiltuipa/chiltuipa/issues/19)) · large
- [ ] Lyrics: missing ones from the internet, timing, full view ([#21](https://github.com/chiltuipa/chiltuipa/issues/21)) · large
- [ ] A small view of the player ([#24](https://github.com/chiltuipa/chiltuipa/issues/24)) · medium
- [ ] Other languages ([#27](https://github.com/chiltuipa/chiltuipa/issues/27)) · large
- [ ] Home page: choose the rows and the view ([#40](https://github.com/chiltuipa/chiltuipa/issues/40)) · medium
- [ ] Blocking of songs and versions ([#215](https://github.com/chiltuipa/chiltuipa/issues/215)) · medium
- [ ] Signs for source, quality and state everywhere ([#244](https://github.com/chiltuipa/chiltuipa/issues/244)) · large
- [ ] Search: the song people mean first, filters ([#266](https://github.com/chiltuipa/chiltuipa/issues/266)) · large
- [ ] Real albums first, a service's grey-market collections below ([#323](https://github.com/chiltuipa/chiltuipa/issues/323)) · large

## Later

- [ ] Outputs page: exclusive and shared use, sample rate and volume lock explained ([#17](https://github.com/chiltuipa/chiltuipa/issues/17)) · large
- [ ] Linux on ARM, a package source for Debian and Ubuntu ([#29](https://github.com/chiltuipa/chiltuipa/issues/29)) · large
- [ ] The same music in several rooms, in step ([#43](https://github.com/chiltuipa/chiltuipa/issues/43)) · large
- [ ] Roon, in both directions ([#48](https://github.com/chiltuipa/chiltuipa/issues/48)) · large
- [ ] Our crates in Chilpa's form ([#62](https://github.com/chiltuipa/chiltuipa/issues/62)) · medium
- [ ] More of the calculated sound measured with audioproof in CI ([#113](https://github.com/chiltuipa/chiltuipa/issues/113)) · medium
- [ ] Spotify Connect ([#122](https://github.com/chiltuipa/chiltuipa/issues/122)) · large
- [ ] A picture of the music, bars and waves ([#234](https://github.com/chiltuipa/chiltuipa/issues/234)) · large
- [ ] A record of one's own use, on one's own machine ([#247](https://github.com/chiltuipa/chiltuipa/issues/247)) · medium
- [ ] DSD: our own converter, and raising music to DSD ([#334](https://github.com/chiltuipa/chiltuipa/issues/334)) · large

## All the time

- [ ] Every feature drops into Chilpa as it is, in crates of its own. If one does not, that is a [bug](https://github.com/chiltuipa/chiltuipa/labels/drop-in).
- [ ] What Chilpa has, we use through its own interface; our own code is only for what is missing.
- [ ] Usable without seeing colours, with the keyboard alone and with a screen reader, tested with Orca; WCAG 2.1 AA is the measure where it fits a terminal. Arrow keys, `j` and `k` speak the row; a page can still be read twice at times ([#26](https://github.com/chiltuipa/chiltuipa/issues/26), [#210](https://github.com/chiltuipa/chiltuipa/issues/210))
- [ ] Each new Chilpa version is tested against, and we move to it as fast as the tests allow ([#214](https://github.com/chiltuipa/chiltuipa/issues/214))
- [ ] More tests with every feature: sound bit for bit, the library never damaged, libraries of 100,000 tracks ([#28](https://github.com/chiltuipa/chiltuipa/issues/28), [#214](https://github.com/chiltuipa/chiltuipa/issues/214))
- [ ] More of the calculated sound measured with audioproof in CI, against stored limits: sample-rate changes, equaliser, ReplayGain, surround ([#113](https://github.com/chiltuipa/chiltuipa/issues/113))

Chilpa has [its own roadmap](https://github.com/vicrodh/chilpa/blob/main/docs/roadmap.md).
Where both plan the same thing, such as a daemon, a control API or controlling
one machine from another, chiltuipa follows Chilpa's way as soon as there is one.

## Done

Finished lines, each with the version it came in.

- [x] Arrow keys beside the vi keys, a line with the keys that matter, and every usual way to quit (part of [#2](https://github.com/chiltuipa/chiltuipa/issues/2), [#3](https://github.com/chiltuipa/chiltuipa/issues/3), [#4](https://github.com/chiltuipa/chiltuipa/issues/4)) (since 0.1.0-demo.3)
- [x] Play from streaming plugins, such as Qobuz and Spotify ([#33](https://github.com/chiltuipa/chiltuipa/issues/33)) (since 0.1.176)
- [x] Network access for the Flatpak, so that servers and streaming work there too ([#45](https://github.com/chiltuipa/chiltuipa/issues/45)) (since 0.1.176)
- [x] Run beside Chilpa on one library, each with its own window, a second chiltuipa told plainly ([#56](https://github.com/chiltuipa/chiltuipa/issues/56)) (since 0.1.217)
- [x] The lock screen, the media keys and the application menu show Chiltuipa with its own icon, from the rpm, deb and Flatpak ([#109](https://github.com/chiltuipa/chiltuipa/issues/109), [#125](https://github.com/chiltuipa/chiltuipa/issues/125)) (since 0.1.217)
- [x] A music server that does not answer is named when you play or queue from it (part of [#10](https://github.com/chiltuipa/chiltuipa/issues/10), which stays open) (since 0.1.217)
- [x] The sound that is calculated is measured in CI with audioproof: DSD to PCM and the volume (part of [#113](https://github.com/chiltuipa/chiltuipa/issues/113)) (since 0.1.217)
- [x] The copies of an album are one entry and the album page shows each copy (part of [#5](https://github.com/chiltuipa/chiltuipa/issues/5)) (since 0.1.176)
- [x] Mouse support, a first part: rows, double click, wheel, tabs and the progress line (part of [#1](https://github.com/chiltuipa/chiltuipa/issues/1)) (since 0.2.0)
- [x] The arrow keys speak the row in a screen reader; `j`, `k` and Down at the end of a list not yet (part of [#26](https://github.com/chiltuipa/chiltuipa/issues/26)) (since 0.1.217)
- [x] Chilpa 0.1.6: chiltuipa opens its library (version 72), asks before it raises an older library and keeps a copy, and respects Chilpa's blacklist wherever music starts (part of [#228](https://github.com/chiltuipa/chiltuipa/issues/228)) (since 0.3.0)
- [x] Song Swarm: one key on a song gives a playlist of songs that fit it, each with its reason; `:infinite` switches Chilpa's endless play (part of [#143](https://github.com/chiltuipa/chiltuipa/issues/143)) (since 0.3.0)
- [x] The folders of the library: look through them, add, read again and take out ([#13](https://github.com/chiltuipa/chiltuipa/issues/13)) (since 0.3.0)
- [x] The playlists of music servers and plugins are listed, opened and played (part of [#12](https://github.com/chiltuipa/chiltuipa/issues/12)) (since 0.3.0)
- [x] A servers page: add a Navidrome, Jellyfin or Plex server, sync, turn off and remove (part of [#19](https://github.com/chiltuipa/chiltuipa/issues/19)) (since 0.3.0)
- [x] A page about a track and its album ([#22](https://github.com/chiltuipa/chiltuipa/issues/22)) (since 0.3.0)
- [x] Open files, folders and links from the command line and with `:open` (part of [#23](https://github.com/chiltuipa/chiltuipa/issues/23)) (since 0.3.0)
- [x] Sleep timer and A-B loop (part of [#24](https://github.com/chiltuipa/chiltuipa/issues/24)) (since 0.3.0)
- [x] A manual page and shell completion ([#32](https://github.com/chiltuipa/chiltuipa/issues/32)) (since 0.3.0)
- [x] Runs of silent filler tracks are folded on a record's page ([#116](https://github.com/chiltuipa/chiltuipa/issues/116)) (since 0.3.0)
- [x] An album or playlist that a plugin found shows its songs when they come, or says why not; artists found by a plugin are not shown yet (part of [#242](https://github.com/chiltuipa/chiltuipa/issues/242)) (since 0.3.0)
- [x] `:q` ends the music, `:detach` leaves it on, the same in every window ([#298](https://github.com/chiltuipa/chiltuipa/issues/298)) (since 0.4.0)
- [x] Song Swarm: another list each time that still fits, in the menu of `o`, and a list you like is kept as a playlist ([#311](https://github.com/chiltuipa/chiltuipa/issues/311), [#314](https://github.com/chiltuipa/chiltuipa/issues/314)) (since 0.4.2)
- [x] Search: `album ...` puts the album first, and the words may stand at the end too ([#308](https://github.com/chiltuipa/chiltuipa/issues/308)) (since 0.4.2)
- [x] A shortened command runs when only one fits, such as `:det` ([#315](https://github.com/chiltuipa/chiltuipa/issues/315)) (since 0.4.2)
- [x] A record you block leaves Discover at once ([#317](https://github.com/chiltuipa/chiltuipa/issues/317)) (since 0.4.2)
- [x] A song of your library is never pushed off the search page by a streaming service ([#324](https://github.com/chiltuipa/chiltuipa/issues/324)) (since 0.4.2)
- [x] Song Swarm from a song of a streaming service ([#325](https://github.com/chiltuipa/chiltuipa/issues/325)) (since 0.4.2)
- [x] Nothing is sent to Chilpa's own online services ([#319](https://github.com/chiltuipa/chiltuipa/issues/319)) (since 0.4.1)
- [x] Every search result names where it comes from, in a column of its own (part of [#244](https://github.com/chiltuipa/chiltuipa/issues/244)) (since 0.4.0)
- [x] `h`, `j`, `k` and `l` do what the arrow keys do on every page (part of [#243](https://github.com/chiltuipa/chiltuipa/issues/243)) (since 0.4.0)
- [x] A page for Chilpa's blacklist (`:blacklist`, `B` on an artist or a record), and a banned artist is never heard: also as a guest, in another spelling, in a queue made before and in the music in the background (part of [#215](https://github.com/chiltuipa/chiltuipa/issues/215)) (since 0.4.0)
- [x] Smart playlists in the list of playlists, and the order of lists and songs (`O`) (part of [#254](https://github.com/chiltuipa/chiltuipa/issues/254)) (since 0.4.0)
- [x] `chiltuipa --play "words"` and `:play words`: music without end on a theme (part of [#241](https://github.com/chiltuipa/chiltuipa/issues/241)) (since 0.4.0)
- [x] A home page with shelves of covers, Chilpa's lists of the week and Discover, the view you choose (part of [#40](https://github.com/chiltuipa/chiltuipa/issues/40)) (since 0.4.0)
- [x] Signs of the sources in search, on a record's page and in the player bar: the service's icon in kitty, otherwise a letter or emoji (part of [#244](https://github.com/chiltuipa/chiltuipa/issues/244)) (since 0.4.0)
- [x] Search puts the best result first in groups, takes words before the text (`artist`, `song`, `album`, `genre`, `year`, a source) and finds playlists by name (part of [#266](https://github.com/chiltuipa/chiltuipa/issues/266)) (since 0.4.0)
- [x] Protocol step 1: a background player that keeps playing when the window is closed; the window comes back to it (part of [#38](https://github.com/chiltuipa/chiltuipa/issues/38)) (since 0.4.0)
- [x] Song Swarm: songs that fit, similar artists first, from a copy of a record too (part of [#143](https://github.com/chiltuipa/chiltuipa/issues/143)) (since 0.4.0)
- [x] Music in the background from services started from a window of the player: songs, records and playlists; radio stays open (part of [#292](https://github.com/chiltuipa/chiltuipa/issues/292)) (since 0.4.0)
- [x] `:enter` chooses what Enter does on an album or a playlist, such as `:enter play` (part of [#291](https://github.com/chiltuipa/chiltuipa/issues/291)) (since 0.4.0)
- [x] A red theme, `:theme red` (part of [#290](https://github.com/chiltuipa/chiltuipa/issues/290)) (since 0.4.0)
- [x] The menu on `o` for albums, artists, playlists and results of services, not only songs (since 0.4.0)
- [x] macOS and Windows (since 0.4.2): on the release page, the macOS program signed by Apple ([#221](https://github.com/chiltuipa/chiltuipa/issues/221), [#224](https://github.com/chiltuipa/chiltuipa/issues/224))
- [x] Plugins from inside the program: catalog, install, sign in, settings, updates ([#339](https://github.com/chiltuipa/chiltuipa/issues/339)) (since 0.4.3)
- [x] Radio without a plugin: `:radio`, saved stations, `--radio`, and Radio Browser search ([#340](https://github.com/chiltuipa/chiltuipa/issues/340)) (since 0.4.3)
- [x] Four ways to begin when there is no music yet ([#341](https://github.com/chiltuipa/chiltuipa/issues/341)) (since 0.4.3)
- [x] The macOS program signed and notarised by the release itself (part of [#338](https://github.com/chiltuipa/chiltuipa/issues/338)) (since 0.4.3)
- [x] macOS: plugins no longer end the program (part of [#373](https://github.com/chiltuipa/chiltuipa/issues/373)) (since 0.4.4)
- [x] Queue page: the right counter, its own text when empty, a word when the server is away ([#158](https://github.com/chiltuipa/chiltuipa/issues/158)) (since 0.4.4)
- [x] Lyrics page: fits again after a change of width, manual scrolling ([#187](https://github.com/chiltuipa/chiltuipa/issues/187)) (since 0.4.4)
- [x] Radio: volume keys on its page, a search that ignores capitals, the immersive view with a big radio and a change of station, the station of the last run by its name (part of [#362](https://github.com/chiltuipa/chiltuipa/issues/362)) (since 0.4.4)
- [x] Radio: more stations play (HLS, such as KBS and Voice of Korea), and what cannot be played is not shown ([#372](https://github.com/chiltuipa/chiltuipa/issues/372)) (since 0.4.4)
- [x] The keys that work everywhere work on every page ([#377](https://github.com/chiltuipa/chiltuipa/issues/377)) (since 0.4.4)
- [x] Our crates get names of their own ([#378](https://github.com/chiltuipa/chiltuipa/issues/378)) (since 0.5.0) · medium
- [x] Light on small computers, part one: memory and speed measured on every change (part of [#395](https://github.com/chiltuipa/chiltuipa/issues/395)) (since 0.5.0) · medium
- [x] Play on speakers of the network: choose them in :outputs (part of [#47](https://github.com/chiltuipa/chiltuipa/issues/47)) (since 0.5.0)
- [x] Plugins page: the list on the left and the selected plugin on the right ([#393](https://github.com/chiltuipa/chiltuipa/issues/393)) (since 0.5.0) · medium
- [x] Selected artist shows their chosen picture, portrait photo, or best credited album cover ([#394](https://github.com/chiltuipa/chiltuipa/issues/394)) (since 0.5.0) · small
- [x] Start and control from the shell, without a window and on the speaker you name; a line for status bars ([#232](https://github.com/chiltuipa/chiltuipa/issues/232)) (since 0.5.0) · medium
- [x] `:q` closes the window and leaves chiltuipa running in the background, `:qa` ends everything (part of [#38](https://github.com/chiltuipa/chiltuipa/issues/38)) (since 0.5.0) · medium
- [x] Radio: the cover of the song that is on, or a photo of the artist ([#375](https://github.com/chiltuipa/chiltuipa/issues/375)) (since 0.5.0) · small
- [x] Radio: HE-AAC v1/v2, chained Ogg, fragmented MP4 HLS, multi-frame ADTS and FLV play in full quality (part of [#382](https://github.com/chiltuipa/chiltuipa/issues/382)) (since 0.5.0) · large
- [x] A short animation at the first start of a new version, a new one for every larger release (part of [#306](https://github.com/chiltuipa/chiltuipa/issues/306)) (since 0.5.0) · medium
