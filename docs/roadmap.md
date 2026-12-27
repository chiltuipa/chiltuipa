# Roadmap

What chiltuipa will be able to do, in the order it is planned. The order can
change with what people ask for. Bugs, wishes and ideas are welcome as
[issues](https://github.com/chiltuipa/chiltuipa/issues).

A ticked line is in a build you can install. Nothing here has a date: a
feature comes out as soon as it is tested and reviewed.

The list is kept up with the code: every pull request that finishes a feature ticks
its line in the same change, and a new wish gets a line when it is accepted. A ticked line says
since which version, as "(since 0.1.0-2)"; a script checks this (see [releasing](releasing.md)).
Finished lines move to the section "Done" at the end of this page, by hand, with their "since" text.

One piece of work runs through the page: the player protocol (`chilpa-remote`), one protocol that
first lets a window talk to a player in the background, then the shell and status bars, then
Chilpa, then another machine. Its steps are marked "Protocol step".

## Now

Planned for 0.4.3. What Chilpa already has or is building we use through its own calls; ours is only the layer on top.

- [ ] Right click opens the menu at the pointer, and text can be copied as everywhere else ([#302](https://github.com/chiltuipa/chiltuipa/issues/302))
- [ ] Music without a window on macOS and Windows ([#328](https://github.com/chiltuipa/chiltuipa/issues/328))
- [ ] Covers that lie in a folder beside the music, such as `Artwork` ([#300](https://github.com/chiltuipa/chiltuipa/issues/300))
- [ ] An artist's page with songs and quality in place of the name on every row ([#307](https://github.com/chiltuipa/chiltuipa/issues/307))
- [ ] An artist's real albums first, a service's grey-market collections below them ([#323](https://github.com/chiltuipa/chiltuipa/issues/323))
- [ ] The first song of a streaming service after `:detach` is not skipped ([#299](https://github.com/chiltuipa/chiltuipa/issues/299))
- [ ] Covers in the right place in foot and xterm inside tmux ([#310](https://github.com/chiltuipa/chiltuipa/issues/310))
- [ ] Song Swarm reads the similar artists a desktop Chilpa has kept ([#321](https://github.com/chiltuipa/chiltuipa/issues/321))
- [ ] The line about the chosen record covers nothing on the home page ([#301](https://github.com/chiltuipa/chiltuipa/issues/301))

And soon:

- [ ] Lyrics from the internet again, from a service of our own ([#319](https://github.com/chiltuipa/chiltuipa/issues/319))
- [ ] Radio in the background, started from a window of the player (part of [#292](https://github.com/chiltuipa/chiltuipa/issues/292))
- [ ] An icon in the panel ([#297](https://github.com/chiltuipa/chiltuipa/issues/297))
- [ ] Waiting for a server that is away ([#294](https://github.com/chiltuipa/chiltuipa/issues/294))
- [ ] Rows of the home page ([#295](https://github.com/chiltuipa/chiltuipa/issues/295))
- [x] macOS and Windows (since 0.4.2): on the release page, the macOS program signed by Apple ([#221](https://github.com/chiltuipa/chiltuipa/issues/221), [#224](https://github.com/chiltuipa/chiltuipa/issues/224))
- [ ] Linux on ARM ([#29](https://github.com/chiltuipa/chiltuipa/issues/29))
- [ ] Import playlist files (.m3u8) ([#287](https://github.com/chiltuipa/chiltuipa/issues/287))
- [ ] Keys that you can change ([#46](https://github.com/chiltuipa/chiltuipa/issues/46))
- [ ] No gaps in the first seconds of a song over a slow connection ([#284](https://github.com/chiltuipa/chiltuipa/issues/284))
- [ ] A package source for Debian and Ubuntu ([#29](https://github.com/chiltuipa/chiltuipa/issues/29))
- [ ] Test data as real libraries are: missing covers, several editions, bad tags ([#286](https://github.com/chiltuipa/chiltuipa/issues/286))
- [ ] Start with the home page as fast as 0.3.0 on a large library ([#289](https://github.com/chiltuipa/chiltuipa/issues/289))
- [ ] Songs without tags: the name taken from the album or the folder ([#285](https://github.com/chiltuipa/chiltuipa/issues/285))

## Next

- [ ] Ban an album or a song of our own, "after this album" and "only these versions", on top of Chilpa's blacklist; the artist ban and the blacklist page are in 0.4.0 ([#215](https://github.com/chiltuipa/chiltuipa/issues/215))
- [ ] Signs for quality, kind and state everywhere, and for the queue, playlists, artists and the home page ([#244](https://github.com/chiltuipa/chiltuipa/issues/244), [#246](https://github.com/chiltuipa/chiltuipa/issues/246))
- [ ] Replaced or deleted files: say what to do, and choose when a folder is read again ([#248](https://github.com/chiltuipa/chiltuipa/issues/248))
- [ ] Keep the background player playing after logout, if you ask for it ([#256](https://github.com/chiltuipa/chiltuipa/issues/256))
- [ ] Loudness for mixes in `--play`: waits for a call of Chilpa that does not change the shared setting ([#241](https://github.com/chiltuipa/chiltuipa/issues/241))
- [ ] Choose the output on real devices, such as USB DACs, with exclusive use and native DSD, and show proof of what reaches it; the outputs page (`:outputs`) has been there since 0.2.0, real devices have not been tested ([#17](https://github.com/chiltuipa/chiltuipa/issues/17), [#18](https://github.com/chiltuipa/chiltuipa/issues/18))
- [ ] Song Swarm by the sound of the songs, with an open model that everybody may have, and a taste learned from your own music on your own machine ([#312](https://github.com/chiltuipa/chiltuipa/issues/312)); from streaming services too; the page, the reasons and the endless list (Chilpa's infinite play) are there since 0.3.0 ([#143](https://github.com/chiltuipa/chiltuipa/issues/143))
- [ ] Protocol step 2: control from the shell and a line for status bars, such as `chiltuipa toggle` and `chiltuipa status --json`; waits for Chilpa's control API, which chiltuipa then follows ([#232](https://github.com/chiltuipa/chiltuipa/issues/232))

## Later

- [ ] Sound devices in the network: Sonos, Roon, and music started from a shell on another device ([#47](https://github.com/chiltuipa/chiltuipa/issues/47), [#48](https://github.com/chiltuipa/chiltuipa/issues/48), [#277](https://github.com/chiltuipa/chiltuipa/issues/277))
- [ ] The background player as a user quadlet ([#257](https://github.com/chiltuipa/chiltuipa/issues/257))
- [ ] A small font of our own for signs, for terminals without pictures ([#267](https://github.com/chiltuipa/chiltuipa/issues/267))
- [ ] Small figures about how well it works, shown or shared by hand ([#262](https://github.com/chiltuipa/chiltuipa/issues/262))
- [ ] Protocol step 3: chiltuipa and Chilpa control each other, and the media keys follow the program in use ([#9](https://github.com/chiltuipa/chiltuipa/issues/9))
- [ ] Protocol step 4: control a player on another machine, with certificates on both sides and a yes for every new pairing ([#41](https://github.com/chiltuipa/chiltuipa/issues/41))
- [ ] Protocol step 5: a music endpoint, a small ARM box at the stereo that is controlled from anywhere in the house ([#217](https://github.com/chiltuipa/chiltuipa/issues/217))
- [ ] Choose which copy of an album plays ([#5](https://github.com/chiltuipa/chiltuipa/issues/5))
- [ ] Open every command from the key list, as a palette, also on keyboards without Latin letters ([#233](https://github.com/chiltuipa/chiltuipa/issues/233))
- [ ] A picture of the music, bars and waves ([#234](https://github.com/chiltuipa/chiltuipa/issues/234))
- [ ] Raise music to DSD while it plays ([#220](https://github.com/chiltuipa/chiltuipa/issues/220))
- [ ] Playlists: rename, reorder, take a track out, import and export, and change or delete a playlist of a music server or a plugin ([#12](https://github.com/chiltuipa/chiltuipa/issues/12))
- [ ] Sort and filter by rating ([#15](https://github.com/chiltuipa/chiltuipa/issues/15))
- [ ] Save the queue as a playlist and keep several queues side by side ([#16](https://github.com/chiltuipa/chiltuipa/issues/16))
- [ ] Browse by genre, year and composer, and keep filters under a name ([#14](https://github.com/chiltuipa/chiltuipa/issues/14))
- [ ] Settings, music servers and plugins from inside the program: the settings, plugins and servers pages exist (since 0.2.0 and 0.3.0); catalog, install, settings, sign-in, and updates for plugins exist since 0.4.3; missing are the settings they do not show yet, DLNA servers, editing a server, offline copies of albums, and plugins' own browsing pages ([#11](https://github.com/chiltuipa/chiltuipa/issues/11), [#19](https://github.com/chiltuipa/chiltuipa/issues/19), [#20](https://github.com/chiltuipa/chiltuipa/issues/20))
- [ ] Lyrics in a full view ([#21](https://github.com/chiltuipa/chiltuipa/issues/21))
- [ ] The rest of the mouse: right click, the cover grid, the lyrics and the buttons of the player ([#1](https://github.com/chiltuipa/chiltuipa/issues/1))
- [ ] Hand files and links to a chiltuipa that is already running, instead of starting another window ([#23](https://github.com/chiltuipa/chiltuipa/issues/23))
- [ ] A small view of the player ([#24](https://github.com/chiltuipa/chiltuipa/issues/24))
- [ ] Your own themes and a few icons ([#25](https://github.com/chiltuipa/chiltuipa/issues/25))
- [ ] Tests for Backspace, Ctrl+H and the Esc delay, and a key line and help that come from one key table ([#2](https://github.com/chiltuipa/chiltuipa/issues/2), [#3](https://github.com/chiltuipa/chiltuipa/issues/3), [#4](https://github.com/chiltuipa/chiltuipa/issues/4))
- [ ] Say who paused the music, and start it again by itself when the sound moves to a Bluetooth headset; the call and the status line do not exist yet ([#35](https://github.com/chiltuipa/chiltuipa/issues/35))
- [ ] A compilation from every kind of music server as one album: found without a size limit since 0.3.0, not tested on every kind of server ([#117](https://github.com/chiltuipa/chiltuipa/issues/117))
- [ ] Choose an own setup or one in sync with Chilpa's ([#8](https://github.com/chiltuipa/chiltuipa/issues/8))
- [ ] Other languages ([#27](https://github.com/chiltuipa/chiltuipa/issues/27))

## Ideas, no promise

- [ ] Sonos ([#47](https://github.com/chiltuipa/chiltuipa/issues/47))
- [ ] Roon, in both directions ([#48](https://github.com/chiltuipa/chiltuipa/issues/48))
- [ ] The same music in several rooms, in sync; a trial first ([#43](https://github.com/chiltuipa/chiltuipa/issues/43))

## All the time

- [ ] Every feature drops into Chilpa as it is, in crates of its own. If one does not, that is a [bug](https://github.com/chiltuipa/chiltuipa/labels/drop-in).
- [ ] What Chilpa has, we use through its own interface; our own code is only for what is missing.
- [ ] Usable without seeing colours, with the keyboard alone and with a screen reader, tested with Orca; WCAG 2.1 AA is the measure where it fits a terminal. Arrow keys, `j` and `k` speak the row; "End of list" is still said twice after an arrow key ([#26](https://github.com/chiltuipa/chiltuipa/issues/26), [#210](https://github.com/chiltuipa/chiltuipa/issues/210))
- [ ] Each new Chilpa version is tested against, and we move to it as fast as the tests allow ([#31](https://github.com/chiltuipa/chiltuipa/issues/31))
- [ ] More tests with every feature: sound bit for bit, the library never damaged, libraries of 100,000 tracks ([#28](https://github.com/chiltuipa/chiltuipa/issues/28), [#30](https://github.com/chiltuipa/chiltuipa/issues/30))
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
- [x] Plugins without the desktop Chilpa: catalog browsing and search, full permission review with checksum verification, plugin settings forms, browser and SSH sign-in, plugin updates, local ZIP installs, custom repositories, and missing system package notices ([#339](https://github.com/chiltuipa/chiltuipa/issues/339)) (since 0.4.3)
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
