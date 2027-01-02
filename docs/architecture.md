# Architecture

Chiltuipa is a music player for your terminal, built on [Chilpa](https://github.com/vicrodh/chilpa). Chilpa's
`chilpa-api` crate (the facade) decides what plays, what each key means and what the sound output
does. This crate holds the state of the window, draws it in character cells and turns the
terminal's keys into the ones the facade reads.

## Crates

`chiltuipa` is the program and its library, described below. Every other crate is described in a file of its own in
[`docs/crates/`](crates/), named like the crate: what it does, which part connects it to the window, and why it needs what
it depends on. There is no list here, so that two changes that each add a crate do not touch the same lines.

The crates `chilpa-chiltuipa-tui-*` are the terminal parts; the other `chilpa-chiltuipa-*` are core crates without any terminal
code. `scripts/setup.sh` copies all of them into Chilpa, whose workspace takes them by a pattern; what a crate adds to
Chilpa's shared files is in [`scripts/patches/<crate>/`](../scripts/patches/)
([how](CONVENTIONS.md#what-a-crate-adds-to-chilpas-files)).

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
| `dj.rs` | DJ mode (`:dj`) where the music is made: one thread writes the next song as a file that begins with the change out of the song before it (`chilpa-chiltuipa-dj-stream::set`), and the file takes the song's place in Chilpa's own queue. Chilpa joins files of one format without a gap, so what sounds is never touched, and off means that nothing of it runs. A file never ends without one behind it that goes on; what somebody else changed in the queue puts everything back that has not sounded; a run that was killed is mended at the next start from the list beside its files. When the listener wants the change now, later or of another kind, the file is written again while the one that is ready stays, and takes its place only when it is there; a song that is left out goes at once, and the rest of the song that plays follows until the new file is there. Used by the window (`app/dj.rs`) and by the engine of the player, which takes it over after `:q`. `dj/next.rs` is the key for the next song: it asks for the change, waits a few seconds at most, and else has the end of what plays written as a short fade by a thread of its own; `dj/words.rs` has the sentences |
| `player/` | The engine of the player process (`player/engine.rs`, `FacadeEngine`): Chilpa's facade behind the `Engine` trait of `chilpa-chiltuipa-tui-player`. It reads the active queue buffer as rows with keys that stay with their entries, reads them again only when the facade's revision or the library changed, gives a number to every entry that is not a library track and keeps its text, and does what the host asks through the facade's own calls. `player/process.rs` and `player/front.rs` make it the player process (`chiltuipa player`, `:detach`), and `app/remote.rs` with `player/client.rs` are the window of it. |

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
