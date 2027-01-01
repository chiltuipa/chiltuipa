# Architecture

Chiltuipa is a music player for your terminal, built on [Chilpa](https://github.com/vicrodh/chilpa). Chilpa's
`chilpa-api` crate (the facade) decides what plays, what each key means and what the sound output
does. This crate holds the state of the window, draws it in character cells and turns the
terminal's keys into the ones the facade reads.

## Crates

- `chiltuipa`: the program and its library, described below.
- `chilpa-chiltuipa-silent` (core crate, no terminal code, no dependency): the one rule for silent filler tracks before a hidden
  song: title `[silence]`, under ten seconds, at least three in a row. Page, queue and skip all use it.
- `chilpa-chiltuipa-ratings` (core crate, no terminal code, no dependency): the scale of a rating (whole stars,
  0 is unrated) and what a number key does to it ([README](../crates/chilpa-chiltuipa-ratings/README.md)). The terminal
  part is `crates/chiltuipa/src/app/rating.rs`; the rating is read and written through `chilpa-api` only.
- `chilpa-chiltuipa-settings` (core crate, no terminal code): the settings page as data, generated from Chilpa's own
  schema (`settings_schema`, `settings_rows`): rows, values, search through the facade, and the questions asked
  before a change that touches playback, needs a restart, is wide in effect or runs a button; a row whose setting has a
  page of its own names that page and the thing on it (`Page`)
  ([README](../crates/chilpa-chiltuipa-settings/README.md)). It writes nothing; a change is returned as a request.
- `chilpa-chiltuipa-tui-settings` (terminal crate): draws that page and reads its keys. The connecting part is
  `crates/chiltuipa/src/app/settings.rs`; every write goes through `App::set` or the facade's `maintain`.
- `chilpa-chiltuipa-outputs` (core crate, no terminal code): the outputs page as data: Chilpa's audio stacks, their outputs,
  the chosen one, and the engine's own words for each ([README](../crates/chilpa-chiltuipa-outputs/README.md)). A choice is returned
  as a request.
- `chilpa-chiltuipa-tui-outputs` (terminal crate): draws that page and reads its keys
  ([README](../crates/chilpa-chiltuipa-tui-outputs/README.md)). The connecting part is `crates/chiltuipa/src/app/outputs.rs`.
- `chilpa-chiltuipa-plugins` (core crate, no terminal code): the plugins page as data, read from the plugin centre's
  document: what is installed, what each plugin asks to be allowed, and the steps to turn one on, off or remove it
  ([README](../crates/chilpa-chiltuipa-plugins/README.md)). A step is returned as a request.
- `chilpa-chiltuipa-tui-plugins` (terminal crate): draws that page and reads its keys
  ([README](../crates/chilpa-chiltuipa-tui-plugins/README.md)). The connecting part is `crates/chiltuipa/src/app/plugins.rs`.
- `chilpa-chiltuipa-serverlist` (core crate, no terminal code): the music servers page as data: the servers, the steps of adding
  one, the question before one is removed, and a typed password that is wiped ([README](../crates/chilpa-chiltuipa-serverlist/README.md)).
  A step is returned as a request.
- `chilpa-chiltuipa-tui-serverlist` (terminal crate): draws that page and reads its keys
  ([README](../crates/chilpa-chiltuipa-tui-serverlist/README.md)). The connecting part is `crates/chiltuipa/src/app/servers.rs`.
- `chilpa-chiltuipa-radio` (core crate, no terminal code): internet radio as data: station addresses, `.m3u` / `.pls` lists,
  saved stations, reconnect backoff, and Radio Browser search. Every hop of a public address is checked so a
  playlist cannot send the client to a loopback or private host ([README](../crates/chilpa-chiltuipa-radio/README.md)).
- `chilpa-chiltuipa-tui-radio` (terminal crate): draws the saved stations page and Radio Browser search
  ([README](../crates/chilpa-chiltuipa-tui-radio/README.md)). The page is connected in `crates/chiltuipa/src/app/radio.rs`; the station that plays is `crates/chiltuipa/src/station.rs`, used by a window that plays by itself and by the player process.
- `chilpa-chiltuipa-lyricview` (core crate, no terminal code): Chilpa's lyrics answer as rows for a sheet, with the sung line
  marked; it reads the answer and fetches nothing. The connecting part is `crates/chiltuipa/src/app/lyricpage.rs`.
- `chilpa-chiltuipa-info` (core crate, no terminal code): Chilpa's answers about a track and its album (tags, credits,
  quality, signal path, the fetched text) as rows for a sheet; it reads the answers and fetches nothing. The
  connecting part is `crates/chiltuipa/src/app/info.rs`.
- `chilpa-chiltuipa-open` (core crate, no terminal code; depends on `url` only): what a launch or `:open` asks to open,
  files and folders or an https music link, checked before anything is read, and `plain`, which cleans a text
  from outside for a notice ([README](../crates/chilpa-chiltuipa-open/README.md)). The terminal part is
  `crates/chiltuipa/src/app/open.rs`; the files are read and the link resolved through `chilpa-api`.
- `chilpa-chiltuipa-timers` (core crate, no terminal code, no dependency): the sleep timer's time left in whole minutes and the loop's marks as clocks ([README](../crates/chilpa-chiltuipa-timers/README.md)). The terminal part is `crates/chiltuipa/src/app/timers.rs`.
- `chilpa-chiltuipa-media` (core crate, Linux): a media control server (MPRIS) under a name, identity and desktop entry
  the caller gives, so that the lock screen and the media widget do not say "Chilpa"
  ([README](../crates/chilpa-chiltuipa-media/README.md)).
- `chilpa-chiltuipa-remote` (core crate, no terminal code, no Chilpa crate): the control protocol of the player
  process of [#38](https://github.com/chiltuipa/chiltuipa/issues/38): JSON messages, length-prefixed
  frames, limits and the version rule, the state model and the mirror (snapshot plus changes, stable item ids, stale answers; and the Unix socket transport with one writer thread per client). It
  depends on `serde`, `serde_json`, `base64` and, on Unix, `libc`, all in Chilpa's lock ([README](../crates/chilpa-chiltuipa-remote/README.md)).
- `chilpa-chiltuipa-tui-player` (frontend crate, no terminal drawing, no `chilpa-api`): the player host of [#38](https://github.com/chiltuipa/chiltuipa/issues/38). One process owns sound and queue and windows are clients on the Unix socket of `chilpa-chiltuipa-remote`: accept loop, `Hello`/`Welcome`/`Refused` with the version rule, one reader thread and one writer per client, one command loop that checks ids against the model, asks an `Engine` (a trait, made on the loop thread by a factory so that it need not be `Send`; `crates/chiltuipa/src/player` puts the facade behind it) and sends the changes it observes, takes `path:` track references and `PlayTracks`, the limits (16 windows, 200 commands a second each) and the quiet period. It depends on `chilpa-chiltuipa-remote` only ([README](../crates/chilpa-chiltuipa-tui-player/README.md)).

## Modules

All in `crates/chiltuipa/src`; the library is `lib.rs`, the program is `main.rs`.

| Module | What it does |
| --- | --- |
| `main.rs` | Starts the program: options (`--add`, `--probe`, `--art`), the log file, the terminal's raw mode and alternate screen, the event loop, and putting the terminal back. |
| `app/` | (a directory since the split; files and lanes in [app-files](app-files.md)) The state of the window (tabs, lists, search, queue, command line) and what each action does to it. Asks the facade; keeps no copy of the library. |
| `ui.rs` | Draws that state with ratatui: lists, the playing line, the key line, help. Text is cut to the column width and stripped of control characters. |
| `keys.rs` | Turns the terminal's key events into the key numbers, modifiers and text the facade reads. Which key does what stays in Chilpa. |
| `term.rs` | Asks the terminal what it can show (picture protocol, colour depth, cell size) and how the listener wants it (`--art`, `NO_COLOR`). |
| `art.rs` | Covers: read, resized and encoded on a thread of its own at a lower priority than the player, kept in memory (32 at most). The window draws only what is ready. |
| `cells.rs` | A cover as coloured characters (octants, quadrants, half blocks) for terminals with no picture protocol. |
| `scale.rs` | Resizing in linear light with Lanczos. |
| `copies.rs` | Joins the rows a library keeps for one record in several folders (same artist and title) into one list entry, and finds the file that holds a whole disc. |
| `editions.rs` | Tells apart editions of one record that sit in the same folder (by folder, format and a track that comes again with another length), so a list does not play songs twice. |
| `torn.rs` | Finds the compilations a music server tore into one album for each artist (the rule is in `chilpa-chiltuipa-copies`), reading the library in small slices, and joins lists and search results by it. |
| `config.rs` | The program's own settings, `key = value` a line, in its own folder. |
| `cli.rs` | The options as one table: `--help`, the manual page (`--man`) and the completion for bash, zsh and fish are made from it. |
| `media.rs` | The desktop's media controls (the lock screen, the media widget, the media keys) under the name `chiltuipa`, through `chilpa-chiltuipa-media`: the desktop's commands run the actions of the keys, and what plays, its status, its position and the volume are told back on each tick. `main` starts it; Chilpa's own media controls are not started (see Media controls below). |
| `player/` | The engine of the player process (`player/engine.rs`, `FacadeEngine`): Chilpa's facade behind the `Engine` trait of `chilpa-chiltuipa-tui-player`. It reads the active queue buffer as rows with keys that stay with their entries, reads them again only when the facade's revision or the library changed, gives a number to every entry that is not a library track and keeps its text, and does what the host asks through the facade's own calls. `player/process.rs` and `player/front.rs` make it the player process (`chiltuipa player`, `:detach`), and `app/remote.rs` with `player/client.rs` are the window of it. |

## Other crates

| Crate | What it does |
| --- | --- |
| `chilpa-chiltuipa-ban` | Whether a song names a banned artist, as its artist or as a stated guest: names compared whole without case, accents or "The"; "feat." and its like taken apart; strings in, yes or no out | 
| `chilpa-chiltuipa-copies` | The copies of an album (formats, resolutions, rips, an SACD image with its files) as one entry, and the best copy by a written rule. Plain data, no terminal code, no dependency (only `proptest` for its tests, see [dependencies](dependencies.md)); [README](../crates/chilpa-chiltuipa-copies/README.md). The terminal part that shows it comes after the split of `app.rs`. It carries no user-visible text, so no `.po` msgid comes with it. |
| `chilpa-chiltuipa-playlists` | What a playlist screen decides apart from drawing: what a playlist may be called, the `:playlist` command words, the picker that chooses where tracks go, the one question before a delete, and what a playlist file (M3U, M3U8) names. Plain data, no terminal code, no dependency (only `proptest` for its tests); [README](../crates/chilpa-chiltuipa-playlists/README.md). Playlists are read and written through `chilpa-api` in Chilpa's own storage; no format is added. Its errors are enums whose `Display` is the English msgid; the terminal part passes them through `t()`. |
| `chilpa-chiltuipa-mouse` | What a mouse does in the window, from where things were drawn: the hit map (tabs, rows, progress line), double clicks and the wheel. Plain data, no terminal code, no dependency (only `proptest` for its tests); [README](../crates/chilpa-chiltuipa-mouse/README.md). The terminal part is `crates/chiltuipa/src/app/mouse.rs`. It carries no user-visible text. |
| `chilpa-chiltuipa-home` | The data of the home page: the sections, their order and size as Chilpa keeps them (`ui.home.sections`, read only), what to ask `chilpa-api` for each, and the first page. No terminal code; depends on `serde_json` only; [README](../crates/chilpa-chiltuipa-home/README.md). It carries no user-visible text (titles are msgids Chilpa already holds), so no `.po` msgid comes with it. The page itself is `app/screens/home.rs`. |
| `chilpa-chiltuipa-mix` | A playlist from one song: reads the library once (`Library`), scores it against a seed from tags and play history and returns songs with a reason each; deterministic, no server asked. No terminal code, no dependency (only `proptest` for its tests); [rules](more-like-this.md). It carries English reason text and the same reasons as data; the terminal part words them through `chilpa_i18n` and brings the `.po` msgids. |
| `chilpa-chiltuipa-dj` | The two texts the parts of DJ mode share: `SongNotes` (what was found out about a song) and `MixSheet` (what the mixer shall do), JSON with a version, checked when read and when written. No files, no sound, no terminal code; depends on `serde` and `serde_json` only; [README](../crates/chilpa-chiltuipa-dj/README.md). Nothing uses it yet. |
| `chilpa-chiltuipa-beats` | Beats, the first beat of the bar and phrases of a piece of a song, each with a certainty measured on music marked by people; for DJ mode, not used yet. Calculates a small open model whose file the caller hands in, or does without one. No terminal code, no files, no network; depends on `sha2` only; [README](../crates/chilpa-chiltuipa-beats/README.md). |
| `chilpa-chiltuipa-voices` | Where somebody sings or raps in a song, when each line begins and ends, and where a change touches no word; for DJ mode, not used yet. Calculates a small open model whose file the caller hands in, and checks lyrics with times against the sound. No terminal code, no files, no network; depends on `sha2` only; [README](../crates/chilpa-chiltuipa-voices/README.md). |
| `chilpa-chiltuipa-separate` | Voice and music separator behind an exchangeable `Separator` trait, with Spleeter 2-stems as its first model (fp16 weights, pure-Rust U-Net, exact `voice + music = input`, cancellation); for DJ mode, not used yet. No terminal code, no files, no network, no GPU, no Python; depends on `matrixmultiply` and `sha2`; [README](../crates/chilpa-chiltuipa-separate/README.md). |
| `chilpa-chiltuipa-dj-plan` | Where DJ mode leaves a song, where the next one comes in and which kind of change fits, from what was found out about both; planned anew while music plays, and always with a plain change ready. For DJ mode, not used yet. No terminal code, no dependency (only `proptest` for its tests); [README](../crates/chilpa-chiltuipa-dj-plan/README.md). It carries English reasons and the same reasons as data; the terminal part will word them through `chilpa_i18n`. |
| `chilpa-chiltuipa-lines` | Which sung or rapped lines of a separated song (voice and music) are worth lifting, and where a line fits over the next song ending 0.4 to 1 s before the next singer starts. Adapted from ClubCraft (MIT OR Apache-2.0). For DJ mode, not used yet. No terminal code, no external dependency (uses `chilpa-chiltuipa-beats`; `proptest` for tests only); [README](../crates/chilpa-chiltuipa-lines/README.md). |
| `chilpa-chiltuipa-tempo` | A song at another speed with the same pitch, steady or beat by beat, and a short voice a semitone up or down with its own colour. For DJ mode, not used yet. No terminal code, no dependency (only `proptest` for its tests); [README](../crates/chilpa-chiltuipa-tempo/README.md). |
| `chilpa-chiltuipa-radio` | Internet radio as data: address checks, playlist files, saved stations, error wording, reconnect backoff, and Radio Browser search. No terminal code; [README](../crates/chilpa-chiltuipa-radio/README.md). The terminal part is `chilpa-chiltuipa-tui-radio`. |
| `chilpa-chiltuipa-tui-radio` | Draws the radio stations page. The page is connected in `crates/chiltuipa/src/app/radio.rs`; the station that plays is `crates/chiltuipa/src/station.rs`, used by a window that plays by itself and by the player process. |

A core crate is copied into Chilpa by `scripts/setup.sh` and added to the workspace and to `tools/lint/arquitectura` by the patch in `scripts/patches/`.

## Invariants

1. **Tag text does not steer the terminal.** Titles, artists, album names and file names are cut
   to the column width and lose their control characters before drawing (`ui::fit`); text
   pasted into the command line is filtered the same way. Everything else drawn (the source line,
   notices and errors, the verdict summary, the search filter) passes `ui::draw`, which takes control characters and
   the invisible ones that turn or hide text (such as U+202E) out of every cell but those of the pictures; the two
   joiners stay, because Persian and emoji are written with them.
2. **No write to a music file.** Chiltuipa reads the library through the facade and writes no
   music file. Its own files are `chiltuipa/config` in the config folder and its log file;
   covers are kept in memory only. Everything else it changes (the queue, what is added with
   `:add`) goes through `chilpa-api` into Chilpa's profile, which Chilpa writes.
3. **The terminal is restored on exit**, on a quit command, an error, a panic and the common signals (`Restore`
   and the panic hook in `main.rs`, which restores before the message is printed): raw mode off,
   alternate screen left, cursor shown, keyboard and paste modes reset, and every mouse reporting mode off (also while the process is stopped by SIGTSTP, and switched on again when it continues).
4. **`chilpa-api` is the only Chilpa crate used.** No other part of Chilpa is a dependency, so
   Chilpa can change inside the facade without this crate noticing
   ([dependencies](dependencies.md)).

How each is checked, and what is not yet checked, is in [test-plan.md](test-plan.md).

## Media controls

The facade starts Chilpa's own media controls (MPRIS, the panel icon and the sleep inhibitor) inside `start_services`, under the name Chilpa. So `main` calls `start_plugins`, `start_scrobbling` and `start_servers` itself, after the library gate, and starts `chilpa-chiltuipa-media` as `chiltuipa` with the desktop entry `io.github.chiltuipa.Chiltuipa`. Chilpa's code is not changed. What this loses against Chilpa's own: no inhibit of idle suspend while playing, no tray icon, no portal. The facade offers no call that starts everything except the media controls, so the one run that upgrades an old library (`--upgrade-library`) must use `start_services`, because the upgrade starts only there and the facade starts its own media controls at the end of it; that run upgrades and leaves, and the next start is a normal one. The smallest Chilpa-side change would be a flag on `Chilpa` that `start_services` and the end of an upgrade honour. A `.desktop` file and an icon with that name are not in the rpm, deb or flatpak yet, so the shell shows the name with a generic icon.
