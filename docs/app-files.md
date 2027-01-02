# Which files of `crates/chiltuipa/src/app/` each lane may touch

`app.rs` is split into `app/` (the largest file is 311 lines; `mod.rs` 239). After the split, features go into the file of their seam, so lanes stop editing the same lines. New behaviour of any size goes into a new file or crate with a one-line registration here; no file may pass 1500 lines.

| File | What it holds | Lane |
|---|---|---|
| `mod.rs` | constants, `App`, `new`, `route`; registration of modules only | nobody adds code here |
| `state.rs` | the data of the window (no I/O): `Rows`, `Item`, `Page`, `CommandLine`, `Menu`, `Sheet`, `Playing`, `Verdict` | lane 1 (player and window), other lanes by PR to lane 1 |
| `compilations.rs` | one entry for a compilation a server tore apart: the groups, the list and search join, the songs of the entry | lane 2 (interface) |
| `pages.rs`, `screens/*.rs` | which page is open, how rows are read, the home page, a record page, a search page | lane 2 (interface) |
| `lists.rs` | list steps, opening a row, the track menu | lane 2 |
| `help.rs`, `focus.rs` | hints, keys sheet, terminal cursor and later announcements | lane 2 (accessibility) |
| `settings.rs` | opens the settings page, hands it the keys, carries out its requests through the facade (Ctrl+C and the quit key pass through) | lane D |
| `rating.rs` | the stars and the heart of the track the listener is on: number keys, the notice, the marks in lists and beside the transport | lane 2 |
| `tabsay.rs` | the name of a tab, drawn in the tab row and said in the notice line when the tab changes | lane C |
| `silent.rs` | the fold of silent filler tracks on a record's page, opening it, and which tracks the queue leaves out when `:skipsilent on` | lane 2 (interface) |
| `command.rs` | the command line | lane 2 |
| `input.rs` | key handling | lane 2 (mouse, key changes) |
| `mouse.rs` | mouse reporting on and off, what a click and the wheel do to the window (the meaning is in `chilpa-chiltuipa-mouse`) | lane 2 |
| `pagemouse.rs` | the settings, outputs, plugins and music servers pages as one kind of thing: never two open, which keys pass an open page (every other key is the page's), when a page is closed because what lies under it changes, and what a click and the wheel do to them | lane 2 |
| `outputs.rs` | opens the outputs page, hands it the keys, carries out its choice through the facade, and watches the devices only while it is open | lane D |
| `folders.rs` | the folders page: looks through the folders of the library, adds one, reads again, takes one out after a question; the words when a reading stops | lane D |
| `ban.rs` | a banned artist is never heard: asks `chilpa-chiltuipa-ban` about the rows `start.rs` is given, takes the songs out that came in some other way (a queue made before, infinite play) in the tick, looks at a long queue a piece at a time, `:strictban` | lane A |
| `blacklist.rs` | the blacklist page and the keys that block: lists Chilpa's blocked artists, records and genres, takes them off, clears a list after a question, switches the blacklist; B and b block or unblock the artist or record under the cursor or on the open page | lane A (0.4.0) |
| `timers.rs` | the sleep timer and the A-B loop in words, and the listener's own timer kept while queues change (`chilpa-chiltuipa-timers`) | lane D |
| `found.rs` | the order of the search page: reads what the library and the sources found, asks `chilpa-chiltuipa-rank` for the order, lays out the best result and a few of each kind, keeps the cursor on its row | lane G |
| `plugins.rs` | opens the plugins page, hands it the keys, carries out its steps through the facade's plugin centre | lane D |
| `lyricpage.rs` | the lyrics page as a sheet that follows the music, `:lyrics reject` and `:lyrics source` | lane D |
| `queue_edit.rs` | the edits of the queue page (move, remove, play next, undo) and their keys | lane 2 |
| `theme.rs` | the `:theme` command; the colors are in `ui/theme.rs` | lane 2 |
| `open.rs` | files, folders and links opened from outside: the background read, the page of the opened media, the link answer | lane 2 (interface) |
| `info.rs` | the information page of a track and its album as a sheet: asked again while an answer is still being filled in | lane D |
| `actions.rs` | what each action does, the calls into `chilpa-api` | lane 3 (outputs) for audio and output actions; lane 1 for playback |
| `playlists.rs` | playlists: the list, one open, play, add to, make, delete (reads and writes through `chilpa-api`; the decisions are in `chilpa-chiltuipa-playlists`) | lane 2 (interface), calls into the facade by lane 3 |
| `playlist_edit.rs` | edits of an open playlist: move, take out, put in, rename, undo and redo (what a block does and what is kept for undo is decided in `chilpa-chiltuipa-playlists::block` and `edit`) | lane 2 (interface), calls into the facade by lane 3 |
| `marking.rs` | several songs at once on an open playlist or the queue page: marks, move to the cursor, copy, paste | lane 2 (interface) |
| `playlist_tidy.rs` | tidying up an open playlist: `:playlist doubles`, `gone`, `sort`, `merge` and `split` (which songs those are is decided in `chilpa-chiltuipa-playlists::tidy`; the changes go through `playlist_edit.rs`) | lane 2 (interface), calls into the facade by lane 3 |
| `playlist_files.rs` | playlist files: `:playlist import`, `import!`, `:open` of a playlist file and `--import-playlist` (the file, the disk and the library are read on a thread; what the file means is decided in `chilpa-chiltuipa-playlists::m3u`), the report, and `:playlist export` with Chilpa's own writer | lane 2 (interface), calls into the facade by lane 3 |
| `volume_start.rs` | looks at the stored volume once at the start: a value that is no number from 0 to 100 becomes 30 % and is said (#208) | lane 3 (outputs) |
| `dj.rs` | `:dj`: the command, the page (what plays, what comes, when and why) and its keys, and the song that is heard in place of the file DJ mode made of it; what DJ mode does to the queue is in `src/dj.rs`, which a window that plays by itself and the player process share | lane 3 |
| `start.rs` | the one place that starts a song or puts one into the queue (Enter, the menu, playlists, results of sources, opened files, the queue page, the media keys, Infinite play on or off); `tests/one_way_in.rs` fails when another file calls a play or queue function of the facade | lane 3 |
| `mix.rs` | Song Swarm: makes one list at a time on ticks (a time budget each) from the songs that `mix_read.rs` chose, keeps what was seen for "another list", turns the answer into a page and a playlist (`chilpa-chiltuipa-mix` decides) | lane 2 |
| `mix_read.rs` | Song Swarm: asks Chilpa's database, on the query thread, which songs can fit the one a list starts from, and how many songs of the library have their genres | lane 2 |
| `mix_alike.rs` | Song Swarm: who sounds like the artist, from what Chilpa keeps or, when switched on, asks; the switch | lane 2 |
| `server_playlists.rs` | playlists of servers and plugins next to the library's own: their owner by the listener's own name, read only in words, playing them with the server gate, the picker's reasons | lane 2 (interface), calls into the facade by lane 3 |
| `tick.rs` | what is collected from the facade on each tick | lane 3 (outputs, devices), lane 1 |
| `servers.rs` | the music servers page (`:servers`): opens it, hands it the keys, carries out its requests through the facade | lane 2 (pages) |
| `radio.rs` | built-in internet radio (`:radio`, `--radio`): the page (the station that plays is `station.rs`, shared with the player); data in `chilpa-chiltuipa-radio`, drawing in `chilpa-chiltuipa-tui-radio` | lane 2 (pages) |

Outside `app/`: `reader.rs` (the screen reader mode: what is said after a key, for every page; a page only puts the cursor on its row) lane 2; `whole.rs` (one write for one frame) lane 2; `ui.rs` (drawing, and the one place that keeps control characters off the screen) lane 2; `ui/folders.rs` (the folders page, drawn) lane D; `ui/blacklist.rs` (the blacklist page, drawn) lane A; `ui/dj.rs` (the page of DJ mode, drawn) lane 3; `ui/playlists.rs` (the choice of a playlist and the question before a delete) lane 2; `main.rs` lane 1.
